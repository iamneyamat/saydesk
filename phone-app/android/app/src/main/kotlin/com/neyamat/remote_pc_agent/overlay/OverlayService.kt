package com.neyamat.remote_pc_agent.overlay

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.content.res.Configuration
import android.graphics.Color
import android.graphics.PixelFormat
import android.graphics.Typeface
import android.graphics.drawable.GradientDrawable
import android.os.Build
import android.os.Handler
import android.os.IBinder
import android.os.Looper
import android.os.VibrationEffect
import android.os.Vibrator
import android.os.VibratorManager
import android.provider.Settings
import android.text.TextUtils
import android.view.Gravity
import android.view.MotionEvent
import android.view.View
import android.view.WindowManager
import android.widget.FrameLayout
import android.widget.ImageView
import android.widget.LinearLayout
import android.widget.TextView
import com.neyamat.remote_pc_agent.MainActivity
import com.neyamat.remote_pc_agent.R
import com.neyamat.remote_pc_agent.Words
import java.util.ArrayDeque
import kotlin.math.abs
import kotlin.math.max
import kotlin.math.min

/**
 * Foreground service that owns the floating bubble, the microphone
 * and the speaker for voice talk with the PC.
 *
 * Modes:
 * - bubble: bubble visible, mic off (specialUse foreground type).
 * - armed: always listening. Mic open, local speech detection only;
 *   sound is discarded in a short ring buffer and nothing leaves the
 *   phone until clear speech is heard. There is no wake word yet:
 *   openWakeWord's ready models are non-commercial licensed and
 *   English-only, and Porcupine is paid — both break the zero-cost
 *   rule, so v2 uses honest speech-triggered listening instead of a
 *   SpeechRecognizer restart loop (which streams audio to a server
 *   and is documented as not for continuous recognition).
 * - connecting: tap/speech happened, waiting for the PC to accept
 *   the voice session (voice_ready). Mic audio already flows to
 *   Dart, which buffers it so the first words are not lost.
 * - talking: Gemini Live session live on the PC; mic streams up,
 *   reply audio plays here, local barge-in flushes playback.
 *
 * Android 14+ rule: a microphone foreground service can only start
 * while the app is visible with mic permission held. Arming always
 * listening therefore happens from inside the app. If the service is
 * killed (battery manager, reboot), listening stays off until the
 * user opens the app again — the panel/notification say so plainly.
 */
class OverlayService : Service(), AudioEngine.Listener {

    enum class Mode { BUBBLE, ARMED, CONNECTING, TALKING }

    private val mainHandler = Handler(Looper.getMainLooper())
    private lateinit var windowManager: WindowManager
    private lateinit var audio: AudioEngine

    private lateinit var words: Words

    private var mode: Mode = Mode.BUBBLE
    private var armedBeforeTalk = false
    private var connectedToPc = false
    private var pcName: String? = null
    private var pcVoiceState: String? = null
    private var lastTranscript: String = ""
    private var errorText: String? = null

    // PC brain state mirrored from Dart: idle / working /
    // thinking / paused. Drives the bubble colour and icon so
    // the state is visible from any app.
    private var brainState: String = "idle"
    private var brainMessage: String? = null

    // The user's voice goes out as silence until the talk ends. Not
    // while the phone's own speech service has the microphone.
    @Volatile private var muted = false
    private var phoneListens = false

    // A question from the PC that waits for the user. Yes/no is
    // answered right here; an open one needs the app's keyboard.
    private var question: String? = null
    private var questionIsYesNo = true

    // Bubble window
    private var rootView: FrameLayout? = null
    private var bubbleView: FloatingButton? = null
    private var panelView: LinearLayout? = null
    private var panelTitle: TextView? = null
    private var panelDetail: TextView? = null
    private var panelAskRow: View? = null
    private var panelAnswerRow: View? = null
    private var panelMainRow: View? = null
    private var panelTalkButton: View? = null
    private var panelStopTalkButton: View? = null
    private var panelMuteButton: TextView? = null
    private var panelJobRow: View? = null
    private var panelPauseButton: TextView? = null
    private var panelListenButton: TextView? = null
    private var expanded = false
    private var layoutParams: WindowManager.LayoutParams? = null

    // Expanding the panel clamps the window left/up so the whole
    // panel is on screen; remember where the bubble was so
    // collapsing puts it back instead of leaving it mid-screen.
    // If the user drags the panel itself, that new place wins.
    private var bubbleXBeforeExpand: Int? = null
    private var panelDragged = false
    private var expandedApplied = false

    // Speech detection (armed mode)
    private val preRoll = ArrayDeque<ByteArray>() // java.util, thread: capture only
    private var noiseFloor = 300.0
    private var speechChunks = 0
    private var lastSpeechMs = 0L
    private var sessionStartedMs = 0L
    private var bargeInChunks = 0
    private var lastBargeInMs = 0L
    private var playbackStartedMs = 0L

    private var connectTimeout: Runnable? = null

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onCreate() {
        super.onCreate()
        windowManager = getSystemService(Context.WINDOW_SERVICE) as WindowManager
        words = Words.of(this)
        audio = AudioEngine(this)
        audio.listener = this
        // Dart may have reported the PC connection before this
        // service existed; start from that truth, not "not
        // connected".
        connectedToPc = OverlayBridge.pcConnected
        pcName = OverlayBridge.pcName
        brainState = OverlayBridge.brainState
        brainMessage = OverlayBridge.brainMessage
        question = OverlayBridge.question
        questionIsYesNo = OverlayBridge.questionIsYesNo
        OverlayBridge.service = this
        createNotificationChannel()
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        // Foreground first, whatever the action: Android requires it
        // within a few seconds of startForegroundService().
        updateForeground()
        when (intent?.action) {
            ACTION_SHOW -> showBubble()
            ACTION_HIDE, ACTION_STOP_ALL -> stopEverything()
            ACTION_ARM -> armAlwaysListening()
            ACTION_DISARM -> disarmAlwaysListening()
            ACTION_START_TALK -> startTalk(fromTap = true)
            ACTION_STOP_TALK -> stopTalk(notifyDart = true)
            ACTION_NOTIFICATION_STOP -> onNotificationStop()
            else -> showBubble()
        }
        return START_STICKY
    }

    override fun onDestroy() {
        cancelConnectTimeout()
        audio.shutdown()
        removeBubble()
        if (OverlayBridge.service == this) OverlayBridge.service = null
        super.onDestroy()
    }

    override fun onConfigurationChanged(newConfig: Configuration) {
        super.onConfigurationChanged(newConfig)
        // Rotation / fold: keep the bubble inside the safe area.
        mainHandler.post { clampToSafeArea(snapToEdge = true) }
    }

    // --- Public control (called from MainActivity channels) ---

    fun showBubble() {
        if (!Settings.canDrawOverlays(this)) {
            errorText = words.say(
                "Allow \"Display over other apps\" first.",
                "আগে \"Display over other apps\" চালু করুন।",
            )
            emitState("stateChanged")
            scheduleStopIfNothingToShow()
            return
        }
        errorText = null
        ensureBubble()
        updateUi()
        emitState("stateChanged")
        // The window could not be added: do not keep a foreground
        // service claiming the button is showing when it is not.
        scheduleStopIfNothingToShow()
    }

    fun armAlwaysListening() {
        ensureBubble()
        if (!hasMicPermission()) {
            errorText = words.say("Allow the microphone first.", "আগে mic-এর permission দিন।")
            updateUi()
            emitState("stateChanged")
            scheduleStopIfNothingToShow()
            return
        }
        if (mode == Mode.BUBBLE) {
            if (!startCaptureChecked()) {
                // Capture never started, so always listening is
                // NOT on — the panel and the app switch must not
                // claim it is.
                armedBeforeTalk = false
                updateUi()
                emitState("stateChanged")
                scheduleStopIfNothingToShow()
                return
            }
            mode = Mode.ARMED
            errorText = null
            updateForeground()
        }
        armedBeforeTalk = true
        updateUi()
        emitState("stateChanged")
    }

    fun disarmAlwaysListening() {
        armedBeforeTalk = false
        if (mode == Mode.ARMED) {
            audio.stopCapture()
            mode = Mode.BUBBLE
            updateForeground()
        } else if (mode == Mode.CONNECTING || mode == Mode.TALKING) {
            // Session keeps running; it will land on the plain bubble.
        }
        updateUi()
        emitState("stateChanged")
        scheduleStopIfNothingToShow()
    }

    /** Mic button (bubble panel, notification, or in-app button). */
    fun startTalk(@Suppress("UNUSED_PARAMETER") fromTap: Boolean) {
        ensureBubble()
        if (mode == Mode.CONNECTING || mode == Mode.TALKING) return
        if (!hasMicPermission()) {
            errorText = words.say("Allow the microphone first.", "আগে mic-এর permission দিন।")
            expanded = true
            updateUi()
            emitState("stateChanged")
            scheduleStopIfNothingToShow()
            return
        }
        if (!OverlayBridge.dartConnected) {
            errorText = words.say("Open the app and connect to your PC first.", "আগে app খুলে PC-র সাথে connect করুন।")
            expanded = true
            updateUi()
            emitState("stateChanged")
            scheduleStopIfNothingToShow()
            return
        }
        if (mode == Mode.BUBBLE && !startCaptureChecked()) {
            scheduleStopIfNothingToShow()
            return
        }
        beginConnecting()
        emitState("talkRequested")
    }

    fun setMuted(on: Boolean) {
        muted = on && !phoneListens && (mode == Mode.CONNECTING || mode == Mode.TALKING)
        updateUi()
    }

    fun stopTalk(notifyDart: Boolean) {
        if (mode != Mode.CONNECTING && mode != Mode.TALKING) return
        endSession()
        if (notifyDart) emitState("stopRequested")
        updateUi()
        emitState("stateChanged")
    }

    fun stopEverything() {
        val wasTalking = mode == Mode.CONNECTING || mode == Mode.TALKING
        cancelConnectTimeout()
        audio.shutdown()
        armedBeforeTalk = false
        mode = Mode.BUBBLE
        removeBubble()
        if (wasTalking) emitState("stopRequested")
        stopForeground(STOP_FOREGROUND_REMOVE)
        stopSelf()
        OverlayBridge.service = null
        // Report mode=off explicitly; this instance is going away.
        val map = HashMap<String, Any?>(stateMap())
        map["mode"] = "off"
        map["event"] = "stateChanged"
        OverlayBridge.emit(map)
    }

    /** The window is built once, so it is made anew in the other language. */
    fun languageChanged() {
        words = Words.of(this)
        createNotificationChannel()
        mainHandler.post {
            if (rootView != null) {
                removeBubble()
                ensureBubble()
            }
            updateUi()
        }
    }

    fun setConnectionStatus(connected: Boolean, name: String?) {
        connectedToPc = connected
        pcName = name
        if (!connected && (mode == Mode.CONNECTING || mode == Mode.TALKING)) {
            // Dart also ends the session; keep the bubble honest.
            endSession()
        }
        updateUi()
    }

    /** Dart mirrors the PC brain state here (working/paused/...). */
    fun setBrainState(state: String, message: String?) {
        brainState = when (state) {
            "working", "thinking", "paused" -> state
            else -> "idle"
        }
        brainMessage = message
        updateUi()
        emitState("stateChanged")
    }

    /** The PC asks something (null = answered or gone). */
    fun setQuestion(text: String?, yesNo: Boolean) {
        val isNew = text != null && text != question
        question = text
        questionIsYesNo = yesNo
        if (isNew) {
            vibrateShort()
            expanded = true
        } else if (text == null) {
            expanded = false
        }
        updateUi()
        emitState("stateChanged")
    }

    /** Keep the bubble below the camera notch, or allow the top edge. */
    fun setNotchAvoid(avoid: Boolean) {
        getSharedPreferences(PREFS, Context.MODE_PRIVATE)
            .edit()
            .putBoolean(KEY_NOTCH_AVOID, avoid)
            .apply()
        mainHandler.post { clampToSafeArea(snapToEdge = false) }
        updateUi()
        emitState("stateChanged")
    }

    private fun notchAvoid(): Boolean =
        getSharedPreferences(PREFS, Context.MODE_PRIVATE)
            .getBoolean(KEY_NOTCH_AVOID, true)

    /**
     * Long-press / panel Stop: stop the PC task and any voice
     * session. The bubble itself stays (Hide removes it).
     */
    private fun stopTaskFromBubble() {
        vibrateShort()
        if (mode == Mode.CONNECTING || mode == Mode.TALKING) {
            stopTalk(notifyDart = false)
        }
        brainState = "idle"
        brainMessage = null
        expanded = false
        updateUi()
        emitState("stopAllRequested")
    }

    /** PC accepted the session (voice_ready from Dart). */
    fun onVoiceReady() {
        if (mode != Mode.CONNECTING) return
        cancelConnectTimeout()
        mode = Mode.TALKING
        pcVoiceState = "listening"
        errorText = null
        audio.beginCommunicationMode()
        updateForeground()
        updateUi()
        emitState("stateChanged")
    }

    /**
     * The PC has no live voice (no Gemini key, no quota). The phone's
     * own speech service listens instead, so it needs the microphone.
     */
    fun onPhoneSpeech() {
        if (mode != Mode.CONNECTING) return
        cancelConnectTimeout()
        audio.stopCapture()
        mode = Mode.TALKING
        muted = false
        phoneListens = true
        pcVoiceState = "listening"
        lastTranscript = ""
        errorText = null
        updateForeground()
        updateUi()
        emitState("stateChanged")
    }

    /** PC refused / lost the session, or Dart timed out. */
    fun onVoiceFailed(message: String) {
        if (mode == Mode.CONNECTING || mode == Mode.TALKING) {
            endSession()
        }
        errorText = message
        expanded = true
        updateUi()
        emitState("stateChanged")
    }

    fun onVoiceState(state: String, message: String?) {
        if (state == "ended") {
            if (mode == Mode.CONNECTING || mode == Mode.TALKING) {
                endSession()
                updateUi()
                emitState("stateChanged")
            }
            return
        }
        pcVoiceState = state
        if (!message.isNullOrBlank()) lastTranscript = message
        updateUi()
    }

    fun onVoiceTranscript(role: String, text: String) {
        lastTranscript = if (role == "assistant") "PC: $text" else words.say("You: $text", "আপনি: $text")
        updateUi()
    }

    fun playReply(pcm: ByteArray) {
        if (mode != Mode.TALKING && mode != Mode.CONNECTING) return
        if (!audio.playbackActive) playbackStartedMs = System.currentTimeMillis()
        audio.playReply(pcm)
    }

    fun flushPlayback() {
        audio.flushPlayback()
    }

    fun stateMap(): Map<String, Any?> = mapOf(
        "supported" to true,
        "canDrawOverlays" to Settings.canDrawOverlays(this),
        "micPermission" to hasMicPermission(),
        "notificationPermission" to hasNotificationPermission(),
        "mode" to when (mode) {
            Mode.BUBBLE -> "bubble"
            Mode.ARMED -> "armed"
            Mode.CONNECTING -> "connecting"
            Mode.TALKING -> "talking"
        },
        // Separate from mode: a tap-started talk is CONNECTING /
        // TALKING too, but always listening is only on when the
        // user turned it on. The app switch reads this, so it
        // never claims always listening during a plain tap talk.
        "alwaysListening" to (armedBeforeTalk || mode == Mode.ARMED),
        "statusText" to statusText(),
        "errorText" to errorText,
        "brainState" to brainState,
        "notchAvoid" to notchAvoid(),
        "muted" to muted,
    )

    // --- Session plumbing ---

    private fun beginConnecting() {
        mode = Mode.CONNECTING
        muted = false
        phoneListens = false
        sessionStartedMs = System.currentTimeMillis()
        lastSpeechMs = sessionStartedMs
        pcVoiceState = null
        errorText = null
        updateForeground()
        updateUi()
        cancelConnectTimeout()
        val timeout = Runnable {
            if (mode == Mode.CONNECTING) {
                // Dart has its own 6 s timer; this is the backstop
                // for when the Flutter engine is gone.
                endSession()
                errorText = words.say(
                    "The PC did not start voice. Check the connection and the Gemini key on the PC.",
                    "PC-তে voice চালু হয়নি। Connection আর PC-র Gemini key ঠিক আছে কিনা দেখুন।",
                )
                expanded = true
                updateUi()
                emitState("stateChanged")
            }
        }
        connectTimeout = timeout
        mainHandler.postDelayed(timeout, CONNECT_TIMEOUT_MS)
    }

    /** Back to armed (if always listening) or plain bubble. */
    private fun endSession() {
        cancelConnectTimeout()
        muted = false
        phoneListens = false
        audio.flushPlayback()
        audio.stopPlayback()
        audio.endCommunicationMode()
        pcVoiceState = null
        speechChunks = 0
        bargeInChunks = 0
        if (armedBeforeTalk) {
            mode = Mode.ARMED
            preRoll.clear()
            // Capture keeps running for speech detection, and starts
            // again after the phone's own speech service had the mic.
            audio.startCapture()
        } else {
            mode = Mode.BUBBLE
            audio.stopCapture()
        }
        updateForeground()
        scheduleStopIfNothingToShow()
    }

    /**
     * Invariant: a plain-bubble service with no bubble window has
     * nothing to show and must not linger as a foreground service
     * claiming "Voice button is showing". This happens when talk
     * was started from inside the app without overlay permission
     * (voice works, no bubble), or the window could not be added.
     * Posted, so callers can finish setting error text and emit
     * their state first; the stop then re-emits mode=off with the
     * same error text. Guards re-check at run time, so a bubble
     * shown or a session started in between cancels the stop.
     */
    private fun scheduleStopIfNothingToShow() {
        mainHandler.post {
            if (mode == Mode.BUBBLE && !armedBeforeTalk && rootView == null) {
                stopEverything()
            }
        }
    }

    private fun cancelConnectTimeout() {
        connectTimeout?.let { mainHandler.removeCallbacks(it) }
        connectTimeout = null
    }

    private fun startCaptureChecked(): Boolean {
        // Upgrade the foreground type before opening the mic so the
        // notification and the green dot tell the truth.
        val previousMode = mode
        mode = Mode.ARMED // temporary, for the type calculation
        try {
            updateForeground()
        } catch (e: SecurityException) {
            mode = previousMode
            errorText = words.say(
                "Android does not allow the microphone from here. Open the app and turn listening on there.",
                "Android এখান থেকে mic চালু করতে দিচ্ছে না। App খুলে ওখান থেকে চালু করুন।",
            )
            expanded = true
            updateUi()
            emitState("stateChanged")
            return false
        }
        mode = previousMode
        val ok = audio.startCapture()
        if (!ok) {
            updateForeground()
        }
        return ok
    }

    // --- AudioEngine.Listener (capture thread) ---

    override fun onMicChunk(pcm: ByteArray, rms: Double) {
        val now = System.currentTimeMillis()
        if (muted) {
            // Silence goes out, and nothing said here counts: it does
            // not talk over the reply, and it does not end the talk.
            bubbleView?.level = 0f
            lastSpeechMs = now
            bargeInChunks = 0
            OverlayBridge.sendMicChunk(ByteArray(pcm.size))
            return
        }
        bubbleView?.level = (rms / 6000.0).coerceIn(0.0, 1.0).toFloat()
        when (mode) {
            Mode.BUBBLE -> Unit // capture should be off
            Mode.ARMED -> onArmedChunk(pcm, rms, now)
            Mode.CONNECTING, Mode.TALKING -> {
                OverlayBridge.sendMicChunk(pcm)
                if (isSpeech(rms)) lastSpeechMs = now
                checkBargeIn(rms, now)
                checkSilenceEnd(now)
            }
        }
    }

    override fun onCaptureError(message: String) {
        mainHandler.post {
            errorText = message
            // The mic is dead, so nothing is listening any more —
            // whatever the mode was. A live session must end too,
            // or Dart/PC keep a voice session with no audio.
            val wasInSession =
                mode == Mode.CONNECTING || mode == Mode.TALKING
            armedBeforeTalk = false
            if (mode == Mode.ARMED) {
                mode = Mode.BUBBLE
                audio.stopCapture()
                updateForeground()
            } else if (wasInSession) {
                endSession()
            }
            expanded = true
            updateUi()
            if (wasInSession) emitState("stopRequested")
            emitState("stateChanged")
            scheduleStopIfNothingToShow()
        }
    }

    private fun onArmedChunk(pcm: ByteArray, rms: Double, @Suppress("UNUSED_PARAMETER") now: Long) {
        // Ring buffer of the last ~600 ms so the first words survive.
        preRoll.addLast(pcm)
        while (preRoll.size > PRE_ROLL_CHUNKS) preRoll.removeFirst()

        if (!isSpeech(rms)) {
            speechChunks = 0
            // Slowly track the room's noise floor.
            noiseFloor = noiseFloor * 0.98 + rms * 0.02
            return
        }
        speechChunks++
        if (speechChunks < SPEECH_TRIGGER_CHUNKS) return
        speechChunks = 0

        // Clear speech heard: start a session. This runs on the
        // capture thread; UI/service work goes to the main thread,
        // but the buffered audio can go to Dart right away.
        val buffered = preRoll.toList()
        preRoll.clear()
        mainHandler.post {
            if (mode != Mode.ARMED) return@post
            vibrateShort()
            beginConnecting()
            for (chunk in buffered) OverlayBridge.sendMicChunk(chunk)
            emitState("talkRequested")
        }
    }

    private fun isSpeech(rms: Double): Boolean =
        rms > max(SPEECH_RMS_MIN, noiseFloor * SPEECH_FLOOR_FACTOR)

    private fun checkBargeIn(rms: Double, now: Long) {
        if (mode != Mode.TALKING || !audio.playbackActive) {
            bargeInChunks = 0
            return
        }
        // Ignore the first moments of playback (echo settling) and
        // require a clearly louder voice than the speaker echo.
        val loudEnough = rms > max(BARGE_IN_RMS_MIN, noiseFloor * 6.0)
        if (!loudEnough || now - playbackStartedMs < 500) {
            bargeInChunks = 0
            return
        }
        if (now - lastBargeInMs < 1500) return
        bargeInChunks++
        if (bargeInChunks < BARGE_IN_CHUNKS) return
        bargeInChunks = 0
        lastBargeInMs = now
        // Stop the reply here first; Dart tells the PC to stop too.
        audio.flushPlayback()
        emitState("interrupt")
    }

    private fun checkSilenceEnd(now: Long) {
        // Only speech-triggered sessions end by themselves, so a TV
        // cannot keep the mic streaming forever. Tap sessions run
        // until the user or the PC ends them.
        if (!armedBeforeTalk || mode != Mode.TALKING) return
        if (audio.playbackActive) return
        if (now - sessionStartedMs < 10_000) return
        if (now - lastSpeechMs < SILENCE_END_MS) return
        mainHandler.post {
            if (mode == Mode.TALKING && armedBeforeTalk) {
                endSession()
                updateUi()
                emitState("stopRequested")
                emitState("stateChanged")
            }
        }
    }

    // --- Bubble window ---

    private fun ensureBubble() {
        if (rootView != null) return
        if (!Settings.canDrawOverlays(this)) return

        val root = FrameLayout(this)
        val bubble = buildBubbleView()
        val panel = buildPanelView()
        panel.visibility = View.GONE
        root.addView(bubble)
        root.addView(panel)
        bubbleView = bubble
        panelView = panel
        rootView = root

        val prefs = getSharedPreferences(PREFS, Context.MODE_PRIVATE)
        val params = WindowManager.LayoutParams(
            WindowManager.LayoutParams.WRAP_CONTENT,
            WindowManager.LayoutParams.WRAP_CONTENT,
            overlayWindowType(),
            WindowManager.LayoutParams.FLAG_NOT_FOCUSABLE or
                WindowManager.LayoutParams.FLAG_NOT_TOUCH_MODAL or
                WindowManager.LayoutParams.FLAG_WATCH_OUTSIDE_TOUCH,
            PixelFormat.TRANSLUCENT,
        )
        params.gravity = Gravity.TOP or Gravity.START
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
            // Never draw into the camera cutout area.
            params.layoutInDisplayCutoutMode =
                WindowManager.LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_NEVER
        }
        val (screenW, _) = screenSize()
        params.x = prefs.getInt(KEY_X, screenW - dp(BUBBLE_SIZE_DP) - dp(12))
        params.y = prefs.getInt(KEY_Y, topSafeInset() + dp(80))
        layoutParams = params

        root.setOnTouchListener { _, event ->
            if (event.action == MotionEvent.ACTION_OUTSIDE && expanded) {
                expanded = false
                updateUi()
                true
            } else {
                false
            }
        }
        // When the window changes size (bubble <-> panel, or the
        // transcript grows), re-clamp with the real new height so
        // the panel never hangs off the right or bottom edge.
        // Clamping only moves the window, so this cannot loop.
        root.addOnLayoutChangeListener { _, left, top, right, bottom,
                oldLeft, oldTop, oldRight, oldBottom ->
            if (right - left != oldRight - oldLeft ||
                bottom - top != oldBottom - oldTop
            ) {
                clampToSafeArea(snapToEdge = false)
            }
        }

        try {
            windowManager.addView(root, params)
        } catch (e: Exception) {
            rootView = null
            errorText = words.say("The floating button could not be shown.", "Button-টা দেখানো গেল না।")
            return
        }
        clampToSafeArea(snapToEdge = false)
    }

    private fun removeBubble() {
        val root = rootView ?: return
        rootView = null
        bubbleView = null
        panelView = null
        expanded = false
        expandedApplied = false
        bubbleXBeforeExpand = null
        try {
            windowManager.removeView(root)
        } catch (_: Exception) {
        }
    }

    private fun buildBubbleView(): FloatingButton {
        val size = dp(BUBBLE_SIZE_DP)
        val bubble = FloatingButton(this)
        bubble.layoutParams = FrameLayout.LayoutParams(size, size)
        attachDrag(bubble, isBubble = true)
        return bubble
    }

    private fun buildPanelView(): LinearLayout {
        val panel = LinearLayout(this)
        panel.orientation = LinearLayout.VERTICAL
        panel.layoutParams = FrameLayout.LayoutParams(dp(PANEL_WIDTH_DP), FrameLayout.LayoutParams.WRAP_CONTENT)
        panel.background = panelBackground(Mood.IDLE)
        panel.setPadding(dp(14), dp(14), dp(14), dp(8))

        val header = LinearLayout(this)
        header.orientation = LinearLayout.HORIZONTAL
        header.gravity = Gravity.CENTER_VERTICAL
        val face = ImageView(this)
        face.setImageResource(R.drawable.ic_stat_saydesk)
        header.addView(face, LinearLayout.LayoutParams(dp(28), dp(28)))
        val texts = LinearLayout(this)
        texts.orientation = LinearLayout.VERTICAL
        val title = TextView(this)
        title.textSize = 16f
        title.typeface = Typeface.create("sans-serif-medium", Typeface.NORMAL)
        texts.addView(title)
        val detail = TextView(this)
        detail.textSize = 14f
        detail.setTextColor(Shade.dim)
        detail.maxLines = 12
        detail.ellipsize = TextUtils.TruncateAt.END
        texts.addView(detail)
        val wordsParams = LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.WRAP_CONTENT, 1f)
        wordsParams.marginStart = dp(12)
        header.addView(texts, wordsParams)
        panel.addView(header)
        panelTitle = title
        panelDetail = detail
        attachDrag(header, isBubble = false)

        // Yes/no about a risky action. The safe answer is the easy one.
        val ask = buttonRow(panel)
        ask.addView(panelButton(PanelButton.Kind.STOP, words.say("Yes, do it", "হ্যাঁ, করো")) { answerQuestion("confirmYes") }, weighted())
        ask.addView(panelButton(PanelButton.Kind.MAIN, words.say("No", "না")) { answerQuestion("confirmNo") }, weighted(dp(8)))
        panelAskRow = ask
        // An open question needs the keyboard, which is in the app.
        val answer = buttonRow(panel)
        answer.addView(panelButton(PanelButton.Kind.MAIN, words.say("Answer in the app", "App-এ উত্তর দিন")) { openApp() }, weighted())
        panelAnswerRow = answer

        val main = buttonRow(panel)
        val talk = panelButton(PanelButton.Kind.MAIN, words.say("Talk", "কথা বলুন")) { startTalk(fromTap = true) }
        main.addView(talk, weighted())
        panelTalkButton = talk
        val quiet = panelButton(PanelButton.Kind.QUIET, words.say("Stop listening", "কথা শেষ")) { stopTalk(notifyDart = true) }
        main.addView(quiet, weighted())
        panelStopTalkButton = quiet
        val mute = panelButton(PanelButton.Kind.QUIET, "") {
            setMuted(!muted)
            emitState("muteChanged")
        }
        main.addView(mute, weighted(dp(8)))
        panelMuteButton = mute
        panelMainRow = main

        val job = buttonRow(panel)
        val pause = panelButton(PanelButton.Kind.QUIET, words.say("Pause", "একটু থামান")) {
            // Dart owns the PC connection; it sends brain_pause /
            // brain_resume and mirrors the new state back here.
            emitState(if (brainState == "paused") "resumeRequested" else "pauseRequested")
        }
        job.addView(pause, weighted())
        panelPauseButton = pause
        job.addView(panelButton(PanelButton.Kind.STOP, words.say("Stop", "থামান")) { stopTaskFromBubble() }, weighted(dp(8)))
        panelJobRow = job

        val more = LinearLayout(this)
        more.orientation = LinearLayout.HORIZONTAL
        val moreParams = LinearLayout.LayoutParams(
            LinearLayout.LayoutParams.MATCH_PARENT,
            LinearLayout.LayoutParams.WRAP_CONTENT,
        )
        moreParams.topMargin = dp(4)
        panel.addView(more, moreParams)
        val listen = panelButton(PanelButton.Kind.TEXT, "") {
            if (armedBeforeTalk || mode == Mode.ARMED) {
                disarmAlwaysListening()
                if (mode == Mode.CONNECTING || mode == Mode.TALKING) {
                    stopTalk(notifyDart = true)
                }
            } else {
                armAlwaysListening()
            }
        }
        more.addView(listen, weighted(weight = 1.5f))
        panelListenButton = listen
        more.addView(panelButton(PanelButton.Kind.TEXT, words.say("Open app", "App খুলুন")) { openApp() }, weighted())
        more.addView(panelButton(PanelButton.Kind.TEXT, words.say("Hide", "সরান")) { stopEverything() }, weighted(weight = 0.7f))
        return panel
    }

    private fun buttonRow(panel: LinearLayout): LinearLayout {
        val row = LinearLayout(this)
        row.orientation = LinearLayout.HORIZONTAL
        val params = LinearLayout.LayoutParams(
            LinearLayout.LayoutParams.MATCH_PARENT,
            LinearLayout.LayoutParams.WRAP_CONTENT,
        )
        params.topMargin = dp(10)
        panel.addView(row, params)
        return row
    }

    private fun weighted(start: Int = 0, weight: Float = 1f): LinearLayout.LayoutParams {
        val params = LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.WRAP_CONTENT, weight)
        params.marginStart = start
        return params
    }

    private fun panelButton(kind: PanelButton.Kind, label: String, tapped: () -> Unit): PanelButton {
        val button = PanelButton(this, kind)
        button.text = label
        button.setOnClickListener { tapped() }
        return button
    }

    /** The answer goes to Dart, which owns the PC connection. */
    private fun answerQuestion(event: String) {
        question = null
        OverlayBridge.question = null
        expanded = false
        updateUi()
        emitState(event)
    }

    private fun attachDrag(view: View, isBubble: Boolean) {
        var downRawX = 0f
        var downRawY = 0f
        var startX = 0
        var startY = 0
        var dragging = false
        var longPressed = false
        val longPressRunnable = Runnable {
            if (isBubble && !dragging) {
                longPressed = true
                stopTaskFromBubble()
            }
        }
        view.setOnTouchListener { _, event ->
            val params = layoutParams ?: return@setOnTouchListener false
            when (event.action) {
                MotionEvent.ACTION_DOWN -> {
                    downRawX = event.rawX
                    downRawY = event.rawY
                    startX = params.x
                    startY = params.y
                    dragging = false
                    longPressed = false
                    if (isBubble) {
                        mainHandler.postDelayed(longPressRunnable, 600)
                    }
                    true
                }
                MotionEvent.ACTION_MOVE -> {
                    val dx = event.rawX - downRawX
                    val dy = event.rawY - downRawY
                    if (!dragging && abs(dx) + abs(dy) > dp(10)) {
                        dragging = true
                        if (!isBubble) panelDragged = true
                        mainHandler.removeCallbacks(longPressRunnable)
                    }
                    if (dragging) {
                        params.x = startX + dx.toInt()
                        params.y = startY + dy.toInt()
                        clampToSafeArea(snapToEdge = false)
                    }
                    true
                }
                MotionEvent.ACTION_UP, MotionEvent.ACTION_CANCEL -> {
                    mainHandler.removeCallbacks(longPressRunnable)
                    if (longPressed) {
                        true
                    } else if (dragging) {
                        clampToSafeArea(snapToEdge = true)
                        savePosition()
                        true
                    } else if (isBubble) {
                        // For accessibility services, which expect a
                        // click event for a tap.
                        view.performClick()
                        if (question != null) {
                            expanded = true
                            updateUi()
                        } else if (mode == Mode.BUBBLE || mode == Mode.ARMED) {
                            // Tap = talk. The panel opens too, so
                            // Stop and Pause stay one tap away.
                            expanded = true
                            startTalk(fromTap = true)
                        } else {
                            expanded = !expanded
                            // updateUi clamps with the panel's real
                            // size once it is laid out; clamping here
                            // would use the bubble's stale height.
                            updateUi()
                        }
                        true
                    } else {
                        false
                    }
                }
                else -> false
            }
        }
    }

    private fun updateUi() {
        mainHandler.post {
            val bubble = bubbleView
            val panel = panelView
            if (bubble != null && panel != null) {
                if (expanded && !expandedApplied) {
                    // Remember the bubble's place before the panel
                    // clamp moves the window.
                    bubbleXBeforeExpand = layoutParams?.x
                    panelDragged = false
                } else if (!expanded && expandedApplied) {
                    // Back to the bubble: return to its old place
                    // unless the user dragged the panel elsewhere.
                    if (!panelDragged) {
                        bubbleXBeforeExpand?.let { layoutParams?.x = it }
                    }
                    bubbleXBeforeExpand = null
                }
                expandedApplied = expanded
                bubble.visibility = if (expanded) View.GONE else View.VISIBLE
                panel.visibility = if (expanded) View.VISIBLE else View.GONE
                val now = mood()
                bubble.mood = now
                bubble.contentDescription = bubbleDescription(now)
                panel.background = panelBackground(now)
                panelTitle?.text = title(now)
                panelTitle?.setTextColor(if (now == Mood.IDLE) Color.WHITE else now.color)
                panelDetail?.text = detail(now)
                // Clamp now (width is known) and again from the
                // layout listener once the new height is real.
                clampToSafeArea(snapToEdge = false)
            }
            val asking = question != null
            val talking = mode == Mode.CONNECTING || mode == Mode.TALKING
            show(panelAskRow, asking && questionIsYesNo)
            show(panelAnswerRow, asking && !questionIsYesNo)
            show(panelMainRow, !asking)
            show(panelTalkButton, !talking)
            show(panelStopTalkButton, talking)
            show(panelMuteButton, talking && !phoneListens)
            panelMuteButton?.text = if (muted) "Unmute" else "Mute"
            show(panelJobRow, !asking && brainState != "idle")
            panelPauseButton?.text = if (brainState == "paused") {
                words.say("Resume", "আবার চালান")
            } else {
                words.say("Pause", "একটু থামান")
            }
            panelListenButton?.text =
                if (armedBeforeTalk || mode == Mode.ARMED) {
                    words.say("Always listen: on", "সবসময় শোনা: চালু")
                } else {
                    words.say("Always listen: off", "সবসময় শোনা: বন্ধ")
                }
            // Keep the notification text in step with the mode.
            try {
                val manager =
                    getSystemService(Context.NOTIFICATION_SERVICE)
                        as NotificationManager
                manager.notify(NOTIFICATION_ID, buildNotification())
            } catch (_: Exception) {
            }
        }
    }

    private fun show(view: View?, visible: Boolean) {
        view?.visibility = if (visible) View.VISIBLE else View.GONE
    }

    /** One honest state, a question first: nothing moves until then. */
    private fun mood(): Mood = when {
        question != null -> Mood.CONFIRM
        !connectedToPc -> Mood.OFFLINE
        brainState == "paused" -> Mood.PAUSED
        brainState == "working" -> Mood.WORKING
        brainState == "thinking" -> Mood.THINKING
        mode == Mode.CONNECTING -> Mood.THINKING
        mode == Mode.TALKING ->
            if (pcVoiceState == "thinking") Mood.THINKING else Mood.LISTENING
        mode == Mode.ARMED -> Mood.LISTENING
        else -> Mood.IDLE
    }

    private fun title(mood: Mood): String = when (mood) {
        Mood.CONFIRM -> if (questionIsYesNo) words.say("Go ahead?", "করব?") else words.say("One question", "একটা কথা জানার ছিল")
        Mood.OFFLINE -> words.say("Not connected", "Connect নেই")
        Mood.PAUSED -> words.say("Paused", "থেমে আছে")
        Mood.WORKING -> words.say("Working", "কাজ চলছে")
        Mood.THINKING ->
            if (mode == Mode.CONNECTING && brainState == "idle") {
                words.say("Connecting", "Connect হচ্ছে")
            } else {
                words.say("Thinking", "ভাবছি")
            }
        Mood.LISTENING -> when {
            pcVoiceState == "speaking" -> words.say("Speaking", "বলছি")
            muted -> words.say("Muted", "Mute করা আছে")
            else -> words.say("Listening", "শুনছি")
        }
        Mood.IDLE -> words.say("Ready", "বলুন")
    }

    private fun detail(mood: Mood): String {
        question?.let { return it }
        errorText?.let { return it }
        return when (mood) {
            Mood.OFFLINE -> words.say("Open the app to connect. Your PC must be on.", "App খুলে connect করুন। PC চালু থাকতে হবে।")
            Mood.PAUSED -> brainMessage?.takeIf { it.isNotBlank() } ?: words.say("Press Resume to go on.", "কাজটা চালাতে \"আবার চালান\" চাপুন।")
            Mood.WORKING -> brainMessage?.takeIf { it.isNotBlank() } ?: words.say("Working on it", "কাজটা করছি")
            Mood.THINKING ->
                if (mode == Mode.CONNECTING) words.say("Getting ready to listen.", "শোনার জন্য ready হচ্ছি।")
                else brainMessage?.takeIf { it.isNotBlank() } ?: words.say("One moment.", "এক মিনিট।")
            Mood.LISTENING -> when {
                muted && pcVoiceState != "speaking" ->
                    words.say("SayDesk hears nothing until you press Unmute.", "Unmute চাপার আগে SayDesk কিছু শুনবে না।")
                mode == Mode.ARMED -> words.say("Always listening. Just start talking.", "সবসময় শুনছি। কথা বললেই শুরু হবে।")
                lastTranscript.isNotEmpty() -> lastTranscript
                pcVoiceState == "speaking" -> words.say("You can talk over me.", "মাঝখানেও কথা বলতে পারেন।")
                else -> words.say("Say what you want done.", "কী করতে হবে বলুন।")
            }
            else -> lastTranscript.ifEmpty { words.say("Tap Talk and say a command.", "\"কথা বলুন\" চেপে বলে দিন কী করতে হবে।") }
        }
    }

    private fun bubbleDescription(mood: Mood): String = when (mood) {
        Mood.CONFIRM -> words.say("SayDesk: your PC has a question. Tap to answer.", "SayDesk: PC কিছু জানতে চায়। উত্তর দিতে চাপুন।")
        else -> words.say(
            "SayDesk: ${title(mood)}. Tap to talk, hold to stop.",
            "SayDesk: ${title(mood)}। কথা বলতে চাপুন, থামাতে ধরে রাখুন।",
        )
    }

    private fun statusText(): String {
        val pc = when {
            connectedToPc && !pcName.isNullOrBlank() -> words.say("Connected to $pcName", "$pcName-এর সাথে connect আছে")
            connectedToPc -> words.say("Connected to the PC", "PC-র সাথে connect আছে")
            else -> words.say("Not connected to the PC", "PC-র সাথে connect নেই")
        }
        val now = mood()
        val stop = words.say(".", "।")
        return if (now == Mood.OFFLINE) "$pc$stop ${detail(now)}" else "$pc$stop ${title(now)}: ${detail(now)}"
    }

    // --- Safe area / position ---

    private fun screenSize(): Pair<Int, Int> {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            val bounds = windowManager.currentWindowMetrics.bounds
            return bounds.width() to bounds.height()
        }
        @Suppress("DEPRECATION")
        val display = windowManager.defaultDisplay
        val size = android.graphics.Point()
        @Suppress("DEPRECATION")
        display.getRealSize(size)
        return size.x to size.y
    }

    /**
     * Top limit: below the status bar and the camera cutout, with
     * room for the green mic dot so the bubble never covers it.
     */
    private fun topSafeInset(): Int {
        if (!notchAvoid()) return dp(6)
        var inset = statusBarHeight()
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
            val cutout = rootView?.rootWindowInsets?.displayCutout
            if (cutout != null) {
                inset = max(inset, cutout.safeInsetTop)
            }
        }
        return inset + dp(28)
    }

    private fun statusBarHeight(): Int {
        val id = resources.getIdentifier("status_bar_height", "dimen", "android")
        return if (id > 0) resources.getDimensionPixelSize(id) else dp(24)
    }

    private fun navBarHeight(): Int {
        val id = resources.getIdentifier(
            "navigation_bar_height",
            "dimen",
            "android",
        )
        return if (id > 0) resources.getDimensionPixelSize(id) else dp(24)
    }

    private fun clampToSafeArea(snapToEdge: Boolean) {
        val root = rootView ?: return
        val params = layoutParams ?: return
        val (screenW, screenH) = screenSize()
        val width = if (expanded) dp(PANEL_WIDTH_DP) else dp(BUBBLE_SIZE_DP)
        val height = if (root.height > 0) root.height else dp(BUBBLE_SIZE_DP)
        val margin = dp(6)
        if (snapToEdge && !expanded) {
            params.x = if (params.x + width / 2 < screenW / 2) {
                margin
            } else {
                screenW - width - margin
            }
        }
        params.x = min(max(params.x, margin), max(margin, screenW - width - margin))
        val top = topSafeInset()
        val bottom = max(top, screenH - height - navBarHeight() - margin)
        params.y = min(max(params.y, top), bottom)
        try {
            windowManager.updateViewLayout(root, params)
        } catch (_: Exception) {
        }
    }

    private fun savePosition() {
        val params = layoutParams ?: return
        getSharedPreferences(PREFS, Context.MODE_PRIVATE)
            .edit()
            .putInt(KEY_X, params.x)
            .putInt(KEY_Y, params.y)
            .apply()
    }

    // --- Foreground service / notification ---

    private fun updateForeground() {
        val notification = buildNotification()
        val micActive = mode != Mode.BUBBLE
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
            var types = ServiceInfo.FOREGROUND_SERVICE_TYPE_SPECIAL_USE
            if (micActive) {
                types = types or ServiceInfo.FOREGROUND_SERVICE_TYPE_MICROPHONE
            }
            startForeground(NOTIFICATION_ID, notification, types)
        } else if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q && micActive) {
            startForeground(
                NOTIFICATION_ID,
                notification,
                ServiceInfo.FOREGROUND_SERVICE_TYPE_MICROPHONE,
            )
        } else {
            startForeground(NOTIFICATION_ID, notification)
        }
    }

    private fun createNotificationChannel() {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.O) return
        val manager =
            getSystemService(Context.NOTIFICATION_SERVICE) as NotificationManager
        val channel = NotificationChannel(
            CHANNEL_ID,
            words.say("Floating button", "ভাসমান button"),
            NotificationManager.IMPORTANCE_LOW,
        )
        channel.description =
            words.say(
                "While the floating button is on or listening.",
                "ভাসমান button চালু থাকলে বা কথা শুনলে।",
            )
        channel.setShowBadge(false)
        manager.createNotificationChannel(channel)
    }

    private fun buildNotification(): Notification {
        val openIntent = PendingIntent.getActivity(
            this,
            1,
            Intent(this, MainActivity::class.java).apply {
                flags = Intent.FLAG_ACTIVITY_NEW_TASK or
                    Intent.FLAG_ACTIVITY_SINGLE_TOP
            },
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
        )
        val stopIntent = PendingIntent.getService(
            this,
            2,
            Intent(this, OverlayService::class.java).apply {
                action = ACTION_NOTIFICATION_STOP
            },
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
        )
        val title = when {
            question != null -> title(Mood.CONFIRM)
            brainState == "paused" -> words.say("The PC has paused", "PC থেমে আছে")
            brainState != "idle" -> words.say("The PC is working", "PC কাজ করছে")
            mode == Mode.BUBBLE -> words.say("The button is on", "Button চালু আছে")
            mode == Mode.ARMED -> words.say("Always listening, mic on", "সবসময় শুনছি, mic চালু")
            mode == Mode.CONNECTING -> words.say("Starting voice…", "Voice চালু হচ্ছে…")
            else -> words.say("Talking to the PC, mic on", "PC-র সাথে কথা চলছে, mic চালু")
        }
        val builder = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            Notification.Builder(this, CHANNEL_ID)
        } else {
            @Suppress("DEPRECATION")
            Notification.Builder(this)
        }
        return builder
            .setSmallIcon(R.drawable.ic_stat_saydesk)
            .setContentTitle(title)
            .setContentText(statusText())
            .setContentIntent(openIntent)
            .setOngoing(true)
            .setOnlyAlertOnce(true)
            .addAction(
                Notification.Action.Builder(
                    null,
                    if (mode == Mode.BUBBLE) words.say("Hide", "সরান") else words.say("Stop", "থামান"),
                    stopIntent,
                ).build(),
            )
            .addAction(
                Notification.Action.Builder(null, words.say("Open app", "App খুলুন"), openIntent)
                    .build(),
            )
            .build()
    }

    private fun onNotificationStop() {
        when (mode) {
            Mode.TALKING, Mode.CONNECTING -> stopTalk(notifyDart = true)
            Mode.ARMED -> {
                disarmAlwaysListening()
                updateUi()
                emitState("stateChanged")
            }
            Mode.BUBBLE -> stopEverything()
        }
    }

    private fun openApp() {
        val intent = Intent(this, MainActivity::class.java).apply {
            flags = Intent.FLAG_ACTIVITY_NEW_TASK or
                Intent.FLAG_ACTIVITY_SINGLE_TOP
        }
        startActivity(intent)
        expanded = false
        updateUi()
    }

    // --- Helpers ---

    private fun emitState(event: String) {
        val map = HashMap<String, Any?>(stateMap())
        map["event"] = event
        OverlayBridge.emit(map)
    }

    private fun hasMicPermission(): Boolean =
        checkSelfPermission(android.Manifest.permission.RECORD_AUDIO) ==
            android.content.pm.PackageManager.PERMISSION_GRANTED

    private fun hasNotificationPermission(): Boolean {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU) return true
        return checkSelfPermission(
            android.Manifest.permission.POST_NOTIFICATIONS,
        ) == android.content.pm.PackageManager.PERMISSION_GRANTED
    }

    private fun overlayWindowType(): Int =
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            WindowManager.LayoutParams.TYPE_APPLICATION_OVERLAY
        } else {
            @Suppress("DEPRECATION")
            WindowManager.LayoutParams.TYPE_PHONE
        }

    private fun panelBackground(mood: Mood): GradientDrawable =
        GradientDrawable().apply {
            shape = GradientDrawable.RECTANGLE
            cornerRadius = dp(24).toFloat()
            setColor(Shade.ground)
            val quiet = mood == Mood.IDLE || mood == Mood.OFFLINE
            setStroke(dp(if (quiet) 1 else 2), mood.color)
        }

    private fun vibrateShort() {
        try {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
                val manager =
                    getSystemService(Context.VIBRATOR_MANAGER_SERVICE)
                        as VibratorManager
                manager.defaultVibrator.vibrate(
                    VibrationEffect.createOneShot(
                        60,
                        VibrationEffect.DEFAULT_AMPLITUDE,
                    ),
                )
            } else {
                @Suppress("DEPRECATION")
                val vibrator =
                    getSystemService(Context.VIBRATOR_SERVICE) as Vibrator
                if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
                    vibrator.vibrate(
                        VibrationEffect.createOneShot(
                            60,
                            VibrationEffect.DEFAULT_AMPLITUDE,
                        ),
                    )
                } else {
                    @Suppress("DEPRECATION")
                    vibrator.vibrate(60)
                }
            }
        } catch (_: Exception) {
        }
    }

    private fun dp(value: Int): Int =
        (value * resources.displayMetrics.density).toInt()

    companion object {
        const val ACTION_SHOW = "com.neyamat.remote_pc_agent.overlay.SHOW"
        const val ACTION_HIDE = "com.neyamat.remote_pc_agent.overlay.HIDE"
        const val ACTION_ARM = "com.neyamat.remote_pc_agent.overlay.ARM"
        const val ACTION_DISARM = "com.neyamat.remote_pc_agent.overlay.DISARM"
        const val ACTION_START_TALK =
            "com.neyamat.remote_pc_agent.overlay.START_TALK"
        const val ACTION_STOP_TALK =
            "com.neyamat.remote_pc_agent.overlay.STOP_TALK"
        const val ACTION_STOP_ALL =
            "com.neyamat.remote_pc_agent.overlay.STOP_ALL"
        const val ACTION_NOTIFICATION_STOP =
            "com.neyamat.remote_pc_agent.overlay.NOTIFICATION_STOP"

        private const val CHANNEL_ID = "remote_pc_agent_voice"
        private const val NOTIFICATION_ID = 4101
        private const val PREFS = "overlay_bubble"
        private const val KEY_X = "bubble_x"
        private const val KEY_Y = "bubble_y"
        private const val KEY_NOTCH_AVOID = "notch_avoid"
        private const val BUBBLE_SIZE_DP = 68
        private const val PANEL_WIDTH_DP = 288

        private const val PRE_ROLL_CHUNKS = 15 // 15 x 40 ms = 600 ms
        private const val SPEECH_TRIGGER_CHUNKS = 6 // 240 ms of speech
        private const val SPEECH_RMS_MIN = 900.0
        private const val SPEECH_FLOOR_FACTOR = 4.0
        private const val BARGE_IN_CHUNKS = 4 // 160 ms
        private const val BARGE_IN_RMS_MIN = 2600.0
        private const val SILENCE_END_MS = 15_000L
        private const val CONNECT_TIMEOUT_MS = 9_000L

        fun start(context: Context, action: String) {
            val intent = Intent(context, OverlayService::class.java).apply {
                this.action = action
            }
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
                context.startForegroundService(intent)
            } else {
                context.startService(intent)
            }
        }
    }
}
