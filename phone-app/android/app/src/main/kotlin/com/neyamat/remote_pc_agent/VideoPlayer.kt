package com.neyamat.remote_pc_agent

import android.media.MediaCodec
import android.media.MediaFormat
import android.os.Build
import android.os.Handler
import android.os.HandlerThread
import android.os.Looper
import android.view.Surface
import io.flutter.plugin.common.BasicMessageChannel
import io.flutter.plugin.common.BinaryCodec
import io.flutter.plugin.common.BinaryMessenger
import io.flutter.plugin.common.MethodChannel
import io.flutter.view.TextureRegistry
import java.nio.ByteBuffer
import java.nio.ByteOrder

/**
 * Shows the PC screen's H.264 video in a Flutter texture.
 *
 * MethodChannel "remote_pc_agent/video": open(width, height) gives the
 * texture id, close(). To Dart: "failed" when this phone cannot play
 * it, "lost" when Android took the surface away (app in background).
 * Binary channel "remote_pc_agent/video_frames": one frame, 4 bytes
 * time in milliseconds and then the H.264 data.
 */
class VideoPlayer(
    private val textures: TextureRegistry,
    messenger: BinaryMessenger,
) {
    private val channel = MethodChannel(messenger, "remote_pc_agent/video")
    private val main = Handler(Looper.getMainLooper())
    private var producer: TextureRegistry.SurfaceProducer? = null
    private var decoder: Decoder? = null

    init {
        channel.setMethodCallHandler { call, result ->
            when (call.method) {
                "open" -> {
                    val width = call.argument<Int>("width") ?: 0
                    val height = call.argument<Int>("height") ?: 0
                    result.success(open(width, height))
                }
                "close" -> {
                    close()
                    result.success(null)
                }
                else -> result.notImplemented()
            }
        }
        BasicMessageChannel(
            messenger,
            "remote_pc_agent/video_frames",
            BinaryCodec.INSTANCE,
        ).setMessageHandler { message: ByteBuffer?, reply ->
            if (message != null && message.remaining() > 4) {
                message.order(ByteOrder.LITTLE_ENDIAN)
                val atMs = message.int.toLong() and 0xffffffffL
                val data = ByteArray(message.remaining())
                message.get(data)
                decoder?.push(data, atMs * 1000)
            }
            reply.reply(null)
        }
    }

    private fun open(width: Int, height: Int): Long? {
        if (width !in 16..4096 || height !in 16..4096) return null
        decoder?.close()
        decoder = null
        val target = producer ?: textures.createSurfaceProducer().also {
            producer = it
            it.setCallback(object : TextureRegistry.SurfaceProducer.Callback {
                override fun onSurfaceCleanup() {
                    // The app went to the background. The PC starts
                    // again with a whole picture when it is back.
                    decoder?.close()
                    decoder = null
                    channel.invokeMethod("lost", null)
                }
            })
        }
        target.setSize(width, height)
        lateinit var mine: Decoder
        mine = Decoder(target.surface, width, height) {
            main.post {
                if (decoder === mine) {
                    close()
                    channel.invokeMethod("failed", null)
                }
            }
        }
        decoder = mine
        return target.id()
    }

    fun close() {
        decoder?.close()
        decoder = null
        producer?.release()
        producer = null
    }

    /** Everything about the codec happens on its own thread. */
    private class Decoder(
        surface: Surface,
        width: Int,
        height: Int,
        private val onFailed: () -> Unit,
    ) : MediaCodec.Callback() {
        private class Frame(val data: ByteArray, val atUs: Long)

        private val thread = HandlerThread("saydesk-video").apply { start() }
        private val handler = Handler(thread.looper)
        private val waiting = ArrayDeque<Frame>()
        private val free = ArrayDeque<Int>()
        private var codec: MediaCodec? = null

        init {
            handler.post {
                attempt {
                    val made = MediaCodec.createDecoderByType(TYPE)
                    codec = made
                    val format =
                        MediaFormat.createVideoFormat(TYPE, width, height)
                    format.setInteger(
                        MediaFormat.KEY_MAX_INPUT_SIZE,
                        MAX_FRAME_BYTES,
                    )
                    format.setInteger(
                        MediaFormat.KEY_COLOR_STANDARD,
                        MediaFormat.COLOR_STANDARD_BT709,
                    )
                    format.setInteger(
                        MediaFormat.KEY_COLOR_RANGE,
                        MediaFormat.COLOR_RANGE_LIMITED,
                    )
                    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
                        format.setInteger(MediaFormat.KEY_LOW_LATENCY, 1)
                    }
                    made.setCallback(this, handler)
                    made.configure(format, surface, null, 0)
                    made.start()
                }
            }
        }

        fun push(data: ByteArray, atUs: Long) {
            handler.post {
                waiting.addLast(Frame(data, atUs))
                feed()
            }
        }

        fun close() {
            handler.post {
                val old = codec
                codec = null
                waiting.clear()
                free.clear()
                try {
                    old?.release()
                } catch (_: Exception) {
                }
                thread.quitSafely()
            }
        }

        private fun feed() {
            val codec = codec ?: return
            attempt {
                while (waiting.isNotEmpty() && free.isNotEmpty()) {
                    val frame = waiting.removeFirst()
                    val index = free.removeFirst()
                    val room = codec.getInputBuffer(index)
                    check(room != null && room.capacity() >= frame.data.size)
                    room.clear()
                    room.put(frame.data)
                    codec.queueInputBuffer(
                        index,
                        0,
                        frame.data.size,
                        frame.atUs,
                        0,
                    )
                }
            }
        }

        private fun attempt(work: () -> Unit) {
            try {
                work()
            } catch (_: Exception) {
                onFailed()
            }
        }

        override fun onInputBufferAvailable(codec: MediaCodec, index: Int) {
            if (codec !== this.codec) return
            free.addLast(index)
            feed()
        }

        override fun onOutputBufferAvailable(
            codec: MediaCodec,
            index: Int,
            info: MediaCodec.BufferInfo,
        ) {
            if (codec !== this.codec) return
            attempt { codec.releaseOutputBuffer(index, info.size > 0) }
        }

        override fun onError(codec: MediaCodec, e: MediaCodec.CodecException) {
            if (codec === this.codec) onFailed()
        }

        override fun onOutputFormatChanged(
            codec: MediaCodec,
            format: MediaFormat,
        ) = Unit
    }

    private companion object {
        const val TYPE = "video/avc"
        const val MAX_FRAME_BYTES = 2 * 1024 * 1024
    }
}
