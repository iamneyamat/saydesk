package com.neyamat.remote_pc_agent.overlay

import android.content.Context
import android.media.AudioAttributes
import android.media.AudioFocusRequest
import android.media.AudioFormat
import android.media.AudioManager
import android.media.AudioRecord
import android.media.AudioTrack
import android.media.MediaRecorder
import android.media.audiofx.AcousticEchoCanceler
import android.media.audiofx.AutomaticGainControl
import android.media.audiofx.NoiseSuppressor
import android.os.Build
import android.os.Handler
import android.os.Looper
import java.util.concurrent.LinkedBlockingQueue
import com.neyamat.remote_pc_agent.Words
import kotlin.math.sqrt

/**
 * Microphone capture (16 kHz PCM) and reply playback (24 kHz PCM)
 * for the Gemini Live session that runs on the PC.
 *
 * Capture uses VOICE_COMMUNICATION so the phone's echo cancellation
 * and noise suppression apply — the reply plays on the same phone's
 * speaker, next to the mic. Chunks are 40 ms (640 samples, 1280
 * bytes): the relay allows 1800 messages/minute per socket, and
 * 40 ms chunks are 1500/minute, safely under the limit.
 */
class AudioEngine(private val context: Context) {

    interface Listener {
        /** One 40 ms mic chunk plus its RMS level (0..32767). */
        fun onMicChunk(pcm: ByteArray, rms: Double)

        /** Capture could not start (no permission, mic busy, ...). */
        fun onCaptureError(message: String)
    }

    var listener: Listener? = null

    private fun say(english: String, bangla: String) =
        Words.of(context).say(english, bangla)

    private val mainHandler = Handler(Looper.getMainLooper())

    @Volatile
    private var capturing = false

    // Bumped on every stop/start so a thread from a previous
    // capture/playback run can never keep working (or report
    // errors) after a quick restart.
    @Volatile
    private var captureGeneration = 0

    @Volatile
    private var playGeneration = 0
    private var captureThread: Thread? = null
    private var audioRecord: AudioRecord? = null
    private var echoCanceler: AcousticEchoCanceler? = null
    private var noiseSuppressor: NoiseSuppressor? = null
    private var gainControl: AutomaticGainControl? = null

    @Volatile
    private var playing = false
    private var playThread: Thread? = null
    private var audioTrack: AudioTrack? = null
    private val playQueue = LinkedBlockingQueue<ByteArray>()

    @Volatile
    private var lastPlaybackWriteMs: Long = 0

    /**
     * True while reply audio is queued or still draining from the
     * track buffer (~200 ms of buffer, so 600 ms of grace after
     * the last write). Computed, not a flag: a flag set on write
     * and cleared in the play loop stays true forever after the
     * last chunk, because the loop then blocks waiting for more
     * audio — which would block barge-in reset and the
     * silence auto-end for the rest of the session.
     */
    val playbackActive: Boolean
        get() = playQueue.isNotEmpty() ||
            (lastPlaybackWriteMs > 0 &&
                System.currentTimeMillis() - lastPlaybackWriteMs < 600)

    private var audioManager: AudioManager? = null
    private var focusRequest: AudioFocusRequest? = null
    private var savedAudioMode: Int = AudioManager.MODE_NORMAL
    private var savedSpeakerphone: Boolean = false
    private var communicationModeOn = false

    val isCapturing: Boolean get() = capturing

    /**
     * Start microphone capture. Returns false (and calls
     * [Listener.onCaptureError]) when the mic cannot be opened.
     * Caller must already hold RECORD_AUDIO.
     */
    fun startCapture(): Boolean = startCapture(0)

    private fun startCapture(sourceIndex: Int): Boolean {
        if (capturing) return true
        val minBuffer = AudioRecord.getMinBufferSize(
            MIC_SAMPLE_RATE,
            AudioFormat.CHANNEL_IN_MONO,
            AudioFormat.ENCODING_PCM_16BIT,
        )
        if (minBuffer <= 0) {
            listener?.onCaptureError(say(
                "This phone cannot record sound the way voice needs it.",
                "এই phone-এ voice-এর মতো করে record করা যায় না।",
            ))
            return false
        }
        val record = try {
            AudioRecord.Builder()
                .setAudioSource(MIC_SOURCES[sourceIndex])
                .setAudioFormat(
                    AudioFormat.Builder()
                        .setEncoding(AudioFormat.ENCODING_PCM_16BIT)
                        .setSampleRate(MIC_SAMPLE_RATE)
                        .setChannelMask(AudioFormat.CHANNEL_IN_MONO)
                        .build(),
                )
                .setBufferSizeInBytes(maxOf(minBuffer, CHUNK_BYTES * 8))
                .build()
        } catch (e: Exception) {
            listener?.onCaptureError(say(
                "The microphone did not start: ${e.message}",
                "Mic চালু হলো না: ${e.message}",
            ))
            return false
        }
        if (record.state != AudioRecord.STATE_INITIALIZED) {
            record.release()
            listener?.onCaptureError(
                say(
                    "The microphone did not start. Check its permission.",
                    "Mic চালু হলো না। Permission আছে কিনা দেখুন।",
                ),
            )
            return false
        }
        attachEffects(record.audioSessionId)
        audioRecord = record
        capturing = true
        try {
            record.startRecording()
        } catch (e: Exception) {
            capturing = false
            releaseRecord()
            listener?.onCaptureError(say(
                "The microphone did not start: ${e.message}",
                "Mic চালু হলো না: ${e.message}",
            ))
            return false
        }
        if (record.recordingState != AudioRecord.RECORDSTATE_RECORDING) {
            capturing = false
            releaseRecord()
            listener?.onCaptureError(
                say(
                    "The microphone is in use, or switched off for the whole phone.",
                    "Mic অন্য app ব্যবহার করছে, না হলে phone-এর mic বন্ধ করা আছে।",
                ),
            )
            return false
        }
        val generation = ++captureGeneration
        captureThread = Thread(
            { captureLoop(record, generation, sourceIndex) },
            "rpca-mic",
        ).apply {
            isDaemon = true
            start()
        }
        return true
    }

    private fun captureLoop(
        record: AudioRecord,
        generation: Int,
        sourceIndex: Int,
    ) {
        val buffer = ByteArray(CHUNK_BYTES)
        // Some phones open the "call" microphone and then give only
        // zeros. A real microphone is never perfectly silent.
        var deadChunks = 0
        var failedReads = 0
        while (capturing && generation == captureGeneration) {
            var filled = 0
            while (capturing && generation == captureGeneration &&
                filled < CHUNK_BYTES
            ) {
                val read = try {
                    record.read(buffer, filled, CHUNK_BYTES - filled)
                } catch (e: Exception) {
                    -1
                }
                if (read <= 0) {
                    // Mic taken by another app or blocked. Brief
                    // hiccups are fine; a mic that keeps failing
                    // for ~2.5 s is dead and must be reported, not
                    // spun on forever while the UI claims to listen.
                    failedReads++
                    if (failedReads >= MAX_FAILED_READS) {
                        if (generation == captureGeneration) {
                            listener?.onCaptureError(
                                say(
                                    "The microphone stopped. Another app may be using it. Tap Talk to try again.",
                                    "Mic বন্ধ হয়ে গেছে, হয়তো অন্য app নিয়েছে। আবার \"কথা বলুন\" চাপুন।",
                                ),
                            )
                        }
                        return
                    }
                    try {
                        Thread.sleep(50)
                    } catch (_: InterruptedException) {
                        return
                    }
                    continue
                }
                failedReads = 0
                filled += read
            }
            if (!capturing || generation != captureGeneration) break
            if (deadChunks >= 0) {
                deadChunks = if (buffer.all { it == 0.toByte() }) deadChunks + 1 else -1
                if (deadChunks >= DEAD_CHUNKS) {
                    mainHandler.post { nextMicSource(generation, sourceIndex) }
                    return
                }
            }
            val chunk = buffer.copyOf()
            listener?.onMicChunk(chunk, rmsOf(chunk))
        }
    }

    /** The microphone gave nothing at all: try it another way. */
    private fun nextMicSource(generation: Int, sourceIndex: Int) {
        if (!capturing || generation != captureGeneration) return
        stopCapture()
        if (sourceIndex + 1 < MIC_SOURCES.size) {
            startCapture(sourceIndex + 1)
        } else {
            listener?.onCaptureError(
                say(
                    "The microphone gives no sound. Close other apps that use it, and check that it is not switched off in the quick settings.",
                    "Mic থেকে কোনো শব্দ আসছে না। অন্য কোনো app mic ব্যবহার করলে বন্ধ করুন, আর উপরের quick settings-এ mic চালু আছে কিনা দেখুন।",
                ),
            )
        }
    }

    fun stopCapture() {
        capturing = false
        captureGeneration++
        captureThread?.interrupt()
        captureThread = null
        releaseRecord()
    }

    private fun releaseRecord() {
        try {
            echoCanceler?.release()
        } catch (_: Exception) {
        }
        try {
            noiseSuppressor?.release()
        } catch (_: Exception) {
        }
        try {
            gainControl?.release()
        } catch (_: Exception) {
        }
        echoCanceler = null
        noiseSuppressor = null
        gainControl = null
        val record = audioRecord
        audioRecord = null
        if (record != null) {
            try {
                record.stop()
            } catch (_: Exception) {
            }
            record.release()
        }
    }

    private fun attachEffects(sessionId: Int) {
        try {
            if (AcousticEchoCanceler.isAvailable()) {
                echoCanceler = AcousticEchoCanceler.create(sessionId)?.apply {
                    enabled = true
                }
            }
        } catch (_: Exception) {
        }
        try {
            if (NoiseSuppressor.isAvailable()) {
                noiseSuppressor = NoiseSuppressor.create(sessionId)?.apply {
                    enabled = true
                }
            }
        } catch (_: Exception) {
        }
        try {
            if (AutomaticGainControl.isAvailable()) {
                gainControl = AutomaticGainControl.create(sessionId)?.apply {
                    enabled = true
                }
            }
        } catch (_: Exception) {
        }
    }

    // --- Reply playback (24 kHz) ---

    /** Queue reply PCM for playback. Starts the player if needed. */
    fun playReply(pcm: ByteArray) {
        if (pcm.isEmpty()) return
        ensurePlayer()
        // Mark active before the first write lands.
        lastPlaybackWriteMs = System.currentTimeMillis()
        playQueue.offer(pcm)
    }

    /**
     * Barge-in: drop everything queued and flush the track now, so
     * the reply stops immediately instead of playing out its buffer.
     */
    fun flushPlayback() {
        playQueue.clear()
        lastPlaybackWriteMs = 0
        val track = audioTrack ?: return
        try {
            track.pause()
            track.flush()
            track.play()
        } catch (_: Exception) {
        }
    }

    fun stopPlayback() {
        playing = false
        playGeneration++
        playQueue.clear()
        lastPlaybackWriteMs = 0
        playThread?.interrupt()
        playThread = null
        val track = audioTrack
        audioTrack = null
        if (track != null) {
            try {
                track.pause()
                track.flush()
                track.stop()
            } catch (_: Exception) {
            }
            track.release()
        }
    }

    private fun ensurePlayer() {
        if (audioTrack != null) return
        val minBuffer = AudioTrack.getMinBufferSize(
            REPLY_SAMPLE_RATE,
            AudioFormat.CHANNEL_OUT_MONO,
            AudioFormat.ENCODING_PCM_16BIT,
        )
        // About 200 ms of buffer: enough to hide network jitter,
        // small enough that barge-in still feels instant.
        val bufferBytes = maxOf(if (minBuffer > 0) minBuffer else 0, 9600)
        val track = AudioTrack.Builder()
            .setAudioAttributes(
                AudioAttributes.Builder()
                    .setUsage(AudioAttributes.USAGE_VOICE_COMMUNICATION)
                    .setContentType(AudioAttributes.CONTENT_TYPE_SPEECH)
                    .build(),
            )
            .setAudioFormat(
                AudioFormat.Builder()
                    .setEncoding(AudioFormat.ENCODING_PCM_16BIT)
                    .setSampleRate(REPLY_SAMPLE_RATE)
                    .setChannelMask(AudioFormat.CHANNEL_OUT_MONO)
                    .build(),
            )
            .setBufferSizeInBytes(bufferBytes)
            .setTransferMode(AudioTrack.MODE_STREAM)
            .build()
        audioTrack = track
        playing = true
        try {
            track.play()
        } catch (_: Exception) {
        }
        val generation = ++playGeneration
        playThread = Thread(
            { playLoop(track, generation) },
            "rpca-speaker",
        ).apply {
            isDaemon = true
            start()
        }
    }

    private fun playLoop(track: AudioTrack, generation: Int) {
        while (playing && generation == playGeneration) {
            val chunk = try {
                playQueue.take()
            } catch (_: InterruptedException) {
                return
            }
            var offset = 0
            while (playing && generation == playGeneration &&
                offset < chunk.size
            ) {
                val written = try {
                    track.write(chunk, offset, chunk.size - offset)
                } catch (_: Exception) {
                    -1
                }
                if (written <= 0) break
                offset += written
                lastPlaybackWriteMs = System.currentTimeMillis()
            }
            // playbackActive is computed from lastPlaybackWriteMs;
            // nothing to clear here when the queue drains.
        }
    }

    // --- Audio focus / communication mode ---

    /**
     * Speakerphone-style routing + audio focus for a conversation.
     * Restored by [endCommunicationMode].
     */
    fun beginCommunicationMode() {
        if (communicationModeOn) return
        val manager =
            context.getSystemService(Context.AUDIO_SERVICE) as? AudioManager
                ?: return
        audioManager = manager
        savedAudioMode = manager.mode
        @Suppress("DEPRECATION")
        savedSpeakerphone = manager.isSpeakerphoneOn
        try {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
                val request = AudioFocusRequest.Builder(
                    AudioManager.AUDIOFOCUS_GAIN_TRANSIENT,
                )
                    .setAudioAttributes(
                        AudioAttributes.Builder()
                            .setUsage(AudioAttributes.USAGE_VOICE_COMMUNICATION)
                            .setContentType(AudioAttributes.CONTENT_TYPE_SPEECH)
                            .build(),
                    )
                    .build()
                focusRequest = request
                manager.requestAudioFocus(request)
            } else {
                @Suppress("DEPRECATION")
                manager.requestAudioFocus(
                    null,
                    AudioManager.STREAM_VOICE_CALL,
                    AudioManager.AUDIOFOCUS_GAIN_TRANSIENT,
                )
            }
        } catch (_: Exception) {
        }
        try {
            manager.mode = AudioManager.MODE_IN_COMMUNICATION
            @Suppress("DEPRECATION")
            manager.isSpeakerphoneOn = true
        } catch (_: Exception) {
        }
        communicationModeOn = true
    }

    fun endCommunicationMode() {
        if (!communicationModeOn) return
        communicationModeOn = false
        val manager = audioManager ?: return
        try {
            @Suppress("DEPRECATION")
            manager.isSpeakerphoneOn = savedSpeakerphone
            manager.mode = savedAudioMode
        } catch (_: Exception) {
        }
        try {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
                focusRequest?.let { manager.abandonAudioFocusRequest(it) }
            } else {
                @Suppress("DEPRECATION")
                manager.abandonAudioFocus(null)
            }
        } catch (_: Exception) {
        }
        focusRequest = null
    }

    fun shutdown() {
        stopCapture()
        stopPlayback()
        endCommunicationMode()
    }

    companion object {
        const val MIC_SAMPLE_RATE = 16000

        private val MIC_SOURCES = intArrayOf(
            MediaRecorder.AudioSource.VOICE_COMMUNICATION,
            MediaRecorder.AudioSource.VOICE_RECOGNITION,
            MediaRecorder.AudioSource.MIC,
        )

        /** 1.2 seconds of nothing but zeros. */
        private const val DEAD_CHUNKS = 30
        const val REPLY_SAMPLE_RATE = 24000

        /** 40 ms of 16 kHz s16le mono. */
        const val CHUNK_BYTES = 1280

        /** ~2.5 s of failed mic reads before reporting it dead. */
        private const val MAX_FAILED_READS = 50

        fun rmsOf(pcm: ByteArray): Double {
            var sum = 0.0
            var i = 0
            while (i + 1 < pcm.size) {
                val sample = (pcm[i].toInt() and 0xff) or (pcm[i + 1].toInt() shl 8)
                val signed = if (sample >= 32768) sample - 65536 else sample
                sum += signed.toDouble() * signed.toDouble()
                i += 2
            }
            val count = pcm.size / 2
            return if (count == 0) 0.0 else sqrt(sum / count)
        }
    }
}
