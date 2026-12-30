package com.neyamat.remote_pc_agent

import android.Manifest
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.provider.Settings
import com.neyamat.remote_pc_agent.overlay.OverlayBridge
import com.neyamat.remote_pc_agent.overlay.OverlayService
import io.flutter.embedding.android.FlutterActivity
import io.flutter.embedding.engine.FlutterEngine
import io.flutter.plugin.common.BasicMessageChannel
import io.flutter.plugin.common.BinaryCodec
import io.flutter.plugin.common.EventChannel
import io.flutter.plugin.common.MethodChannel
import java.nio.ByteBuffer

/**
 * Platform channels for the floating voice button.
 *
 * - MethodChannel "remote_pc_agent/overlay": commands from Dart.
 * - EventChannel "remote_pc_agent/overlay_events": state + bubble
 *   actions to Dart.
 * - BasicMessageChannel "remote_pc_agent/audio_up": mic PCM to Dart.
 * - BasicMessageChannel "remote_pc_agent/audio_down": reply PCM
 *   from Dart to the native player.
 */
class MainActivity : FlutterActivity() {

    private var pendingPermissionResult: MethodChannel.Result? = null
    private var pendingPermissionCode: Int = 0
    private var video: VideoPlayer? = null
    private var files: PhoneFiles? = null

    /** False when Android brings the app back with its old intent. */
    private var newlyOpened = true

    override fun onCreate(savedInstanceState: Bundle?) {
        newlyOpened = savedInstanceState == null &&
            (intent.flags and Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY) == 0
        super.onCreate(savedInstanceState)
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        files?.take(intent)
    }

    @Deprecated("Deprecated in Java")
    @Suppress("DEPRECATION")
    override fun onActivityResult(requestCode: Int, resultCode: Int, data: Intent?) {
        if (files?.onResult(requestCode, resultCode, data) != true) {
            super.onActivityResult(requestCode, resultCode, data)
        }
    }

    override fun configureFlutterEngine(flutterEngine: FlutterEngine) {
        super.configureFlutterEngine(flutterEngine)
        val messenger = flutterEngine.dartExecutor.binaryMessenger
        Vault.attach(messenger)
        video = VideoPlayer(flutterEngine.renderer, messenger)
        files = PhoneFiles(this, messenger).also { if (newlyOpened) it.take(intent) }
        newlyOpened = false

        MethodChannel(messenger, "remote_pc_agent/overlay")
            .setMethodCallHandler { call, result ->
                when (call.method) {
                    "getState" -> result.success(stateMap())
                    "setLanguage" -> {
                        Words.set(this, call.argument<Boolean>("bangla") == true)
                        OverlayBridge.service?.languageChanged()
                        PadWidget.refresh(this)
                        result.success(true)
                    }
                    "openOverlaySettings" -> result.success(openOverlaySettings())
                    "openAppSettings" -> result.success(openAppSettings())
                    "requestMicPermission" -> requestPermission(
                        Manifest.permission.RECORD_AUDIO,
                        REQUEST_MIC,
                        result,
                    )
                    "requestNotificationPermission" -> {
                        if (Build.VERSION.SDK_INT >=
                            Build.VERSION_CODES.TIRAMISU
                        ) {
                            requestPermission(
                                Manifest.permission.POST_NOTIFICATIONS,
                                REQUEST_NOTIFICATIONS,
                                result,
                            )
                        } else {
                            result.success(true)
                        }
                    }
                    "showBubble" -> {
                        OverlayService.start(this, OverlayService.ACTION_SHOW)
                        result.success(true)
                    }
                    "hideBubble", "stopAll" -> {
                        OverlayBridge.service?.stopEverything()
                            ?: OverlayService.start(
                                this,
                                OverlayService.ACTION_STOP_ALL,
                            )
                        result.success(true)
                    }
                    "armAlwaysListening" -> {
                        // Started from this visible activity, which is
                        // what Android 14+ requires for a microphone
                        // foreground service.
                        OverlayService.start(this, OverlayService.ACTION_ARM)
                        result.success(true)
                    }
                    "disarmAlwaysListening" -> {
                        OverlayBridge.service?.disarmAlwaysListening()
                        result.success(true)
                    }
                    "startTalk" -> {
                        OverlayService.start(
                            this,
                            OverlayService.ACTION_START_TALK,
                        )
                        result.success(true)
                    }
                    "stopTalk" -> {
                        OverlayBridge.service?.stopTalk(notifyDart = false)
                        result.success(true)
                    }
                    "setMuted" -> {
                        OverlayBridge.service?.setMuted(call.argument<Boolean>("muted") ?: false)
                        result.success(true)
                    }
                    "setConnectionStatus" -> {
                        val connected =
                            call.argument<Boolean>("connected") ?: false
                        val pcName = call.argument<String>("pcName")
                        // Remember it even if the service has not
                        // started yet; it reads this in onCreate.
                        OverlayBridge.pcConnected = connected
                        OverlayBridge.pcName = pcName
                        OverlayBridge.service?.setConnectionStatus(
                            connected,
                            pcName,
                        )
                        result.success(true)
                    }
                    "voiceReady" -> {
                        OverlayBridge.service?.onVoiceReady()
                        result.success(true)
                    }
                    "phoneSpeech" -> {
                        OverlayBridge.service?.onPhoneSpeech()
                        result.success(true)
                    }
                    "voiceFailed" -> {
                        val message = call.argument<String>("message")
                            ?: Words.of(this).say("Voice could not start.", "Voice চালু হলো না।")
                        OverlayBridge.service?.onVoiceFailed(message)
                        result.success(true)
                    }
                    "voiceState" -> {
                        val state = call.argument<String>("state") ?: ""
                        val message = call.argument<String>("message")
                        OverlayBridge.service?.onVoiceState(state, message)
                        result.success(true)
                    }
                    "voiceTranscript" -> {
                        val role = call.argument<String>("role") ?: "user"
                        val text = call.argument<String>("text") ?: ""
                        OverlayBridge.service?.onVoiceTranscript(role, text)
                        result.success(true)
                    }
                    "flushPlayback" -> {
                        OverlayBridge.service?.flushPlayback()
                        result.success(true)
                    }
                    "setBrainState" -> {
                        val state = call.argument<String>("state") ?: "idle"
                        val message = call.argument<String>("message")
                        // Remember it even if the service has not
                        // started yet; it reads this in onCreate.
                        OverlayBridge.brainState = state
                        OverlayBridge.brainMessage = message
                        OverlayBridge.service?.setBrainState(state, message)
                        result.success(true)
                    }
                    "setQuestion" -> {
                        val text = call.argument<String>("text")
                        val yesNo = call.argument<Boolean>("yesNo") ?: true
                        OverlayBridge.question = text
                        OverlayBridge.questionIsYesNo = yesNo
                        OverlayBridge.service?.setQuestion(text, yesNo)
                        result.success(true)
                    }
                    "setNotchAvoid" -> {
                        val avoid = call.argument<Boolean>("avoid") ?: true
                        val service = OverlayBridge.service
                        if (service != null) {
                            service.setNotchAvoid(avoid)
                        } else {
                            // Service not running: save the choice
                            // where it will read it on start.
                            getSharedPreferences(
                                "overlay_bubble",
                                Context.MODE_PRIVATE,
                            ).edit().putBoolean("notch_avoid", avoid).apply()
                        }
                        result.success(true)
                    }
                    "showNoticeNotification" -> {
                        val title = call.argument<String>("title")
                            ?: Words.of(this).say("From your PC", "PC থেকে খবর")
                        val body = call.argument<String>("body") ?: ""
                        result.success(
                            showNoticeNotification(
                                title,
                                body,
                                call.argument<ByteArray>("picture"),
                            ),
                        )
                    }
                    else -> result.notImplemented()
                }
            }

        EventChannel(messenger, "remote_pc_agent/overlay_events")
            .setStreamHandler(object : EventChannel.StreamHandler {
                override fun onListen(
                    arguments: Any?,
                    events: EventChannel.EventSink?,
                ) {
                    OverlayBridge.eventSink = events
                }

                override fun onCancel(arguments: Any?) {
                    OverlayBridge.eventSink = null
                }
            })

        val audioUp = BasicMessageChannel(
            messenger,
            "remote_pc_agent/audio_up",
            BinaryCodec.INSTANCE,
        )
        OverlayBridge.audioUpChannel = audioUp
        OverlayBridge.watchNetwork(applicationContext)

        BasicMessageChannel(
            messenger,
            "remote_pc_agent/audio_down",
            BinaryCodec.INSTANCE,
        ).setMessageHandler { message: ByteBuffer?, reply ->
            if (message != null) {
                val bytes = ByteArray(message.remaining())
                message.get(bytes)
                OverlayBridge.service?.playReply(bytes)
            }
            reply.reply(null)
        }
    }

    override fun cleanUpFlutterEngine(flutterEngine: FlutterEngine) {
        video?.close()
        video = null
        files?.close()
        files = null
        super.cleanUpFlutterEngine(flutterEngine)
    }

    private fun stateMap(): Map<String, Any?> {
        val service = OverlayBridge.service
        if (service != null) return service.stateMap()
        return mapOf(
            "supported" to true,
            "canDrawOverlays" to Settings.canDrawOverlays(this),
            "micPermission" to hasPermission(Manifest.permission.RECORD_AUDIO),
            "notificationPermission" to (
                Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU ||
                    hasPermission(Manifest.permission.POST_NOTIFICATIONS)
                ),
            "mode" to "off",
            "alwaysListening" to false,
            "statusText" to "",
            "errorText" to null,
            "brainState" to OverlayBridge.brainState,
            "notchAvoid" to getSharedPreferences(
                "overlay_bubble",
                Context.MODE_PRIVATE,
            ).getBoolean("notch_avoid", true),
        )
    }

    /**
     * A notice from the PC (timer finished, reminder, ...) as a
     * real notification, seen from any app. False when the user
     * has not allowed notifications; the in-app banner and log
     * still carry the news.
     */
    private fun showNoticeNotification(
        title: String,
        body: String,
        picture: ByteArray?,
    ): Boolean {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU &&
            !hasPermission(Manifest.permission.POST_NOTIFICATIONS)
        ) {
            return false
        }
        val manager =
            getSystemService(Context.NOTIFICATION_SERVICE) as NotificationManager
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            // Again every time: that is how the name follows the language.
            val words = Words.of(this)
            val channel = NotificationChannel(
                NOTICE_CHANNEL_ID,
                words.say("From the PC", "PC থেকে খবর"),
                NotificationManager.IMPORTANCE_HIGH,
            )
            channel.description = words.say(
                "Questions, timers and finished work.",
                "PC-র প্রশ্ন, timer আর কাজ শেষের খবর।",
            )
            manager.createNotificationChannel(channel)
        }
        val openIntent = PendingIntent.getActivity(
            this,
            3,
            Intent(this, MainActivity::class.java).apply {
                flags = Intent.FLAG_ACTIVITY_NEW_TASK or
                    Intent.FLAG_ACTIVITY_SINGLE_TOP
            },
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
        )
        val builder = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            Notification.Builder(this, NOTICE_CHANNEL_ID)
        } else {
            @Suppress("DEPRECATION")
            Notification.Builder(this)
        }
        val shown = picture?.let(::notificationPicture)
        val style = if (shown == null) {
            Notification.BigTextStyle().bigText(body)
        } else {
            Notification.BigPictureStyle().bigPicture(shown).setSummaryText(body)
        }
        if (shown != null) builder.setLargeIcon(shown)
        val notification = builder
            .setSmallIcon(R.drawable.ic_stat_saydesk)
            .setColor(getColor(R.color.ic_launcher_background))
            .setContentTitle(title)
            .setContentText(body)
            .setStyle(style)
            .setContentIntent(openIntent)
            .setAutoCancel(true)
            .build()
        val id = 5000 + (System.currentTimeMillis() % 100000).toInt()
        manager.notify(id, notification)
        return true
    }

    /** Small enough for a notification, which travels between processes. */
    private fun notificationPicture(jpeg: ByteArray): Bitmap? {
        val look = BitmapFactory.Options().apply { inJustDecodeBounds = true }
        BitmapFactory.decodeByteArray(jpeg, 0, jpeg.size, look)
        var part = 1
        while (look.outWidth / part > 1024) part *= 2
        return BitmapFactory.decodeByteArray(
            jpeg,
            0,
            jpeg.size,
            BitmapFactory.Options().apply { inSampleSize = part },
        )
    }

    private fun hasPermission(permission: String): Boolean =
        checkSelfPermission(permission) == PackageManager.PERMISSION_GRANTED

    private fun requestPermission(
        permission: String,
        requestCode: Int,
        result: MethodChannel.Result,
    ) {
        if (hasPermission(permission)) {
            result.success(true)
            return
        }
        pendingPermissionResult?.success(false)
        pendingPermissionResult = result
        pendingPermissionCode = requestCode
        requestPermissions(arrayOf(permission), requestCode)
    }

    override fun onRequestPermissionsResult(
        requestCode: Int,
        permissions: Array<out String>,
        grantResults: IntArray,
    ) {
        super.onRequestPermissionsResult(requestCode, permissions, grantResults)
        if (requestCode != pendingPermissionCode) return
        val granted = grantResults.isNotEmpty() &&
            grantResults[0] == PackageManager.PERMISSION_GRANTED
        pendingPermissionResult?.success(granted)
        pendingPermissionResult = null
        // Let Dart refresh the setup screen right away.
        val map = HashMap<String, Any?>(stateMap())
        map["event"] = "stateChanged"
        OverlayBridge.emit(map)
    }

    /**
     * "Display over other apps" has no permission pop-up: send the
     * user to the system Settings screen. On Android 11+ the package
     * URI may be ignored and the full app list opens instead, which
     * the setup screen explains before this is tapped.
     */
    private fun openOverlaySettings(): Boolean {
        val intents = listOf(
            Intent(
                Settings.ACTION_MANAGE_OVERLAY_PERMISSION,
                Uri.parse("package:$packageName"),
            ),
            Intent(Settings.ACTION_MANAGE_OVERLAY_PERMISSION),
        )
        for (intent in intents) {
            try {
                startActivity(intent)
                return true
            } catch (_: Exception) {
            }
        }
        return openAppSettings()
    }

    private fun openAppSettings(): Boolean {
        return try {
            startActivity(
                Intent(
                    Settings.ACTION_APPLICATION_DETAILS_SETTINGS,
                    Uri.parse("package:$packageName"),
                ),
            )
            true
        } catch (_: Exception) {
            false
        }
    }

    companion object {
        private const val NOTICE_CHANNEL_ID = "remote_pc_agent_notices"
        private const val REQUEST_MIC = 4102
        private const val REQUEST_NOTIFICATIONS = 4103
    }
}
