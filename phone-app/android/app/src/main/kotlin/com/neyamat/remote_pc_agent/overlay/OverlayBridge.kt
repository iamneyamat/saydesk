package com.neyamat.remote_pc_agent.overlay

import android.content.Context
import android.net.ConnectivityManager
import android.net.Network
import android.os.Handler
import android.os.Looper
import io.flutter.plugin.common.BasicMessageChannel
import io.flutter.plugin.common.EventChannel
import java.nio.ByteBuffer

/**
 * Shared state between MainActivity (platform channels) and
 * OverlayService (bubble + mic + speaker).
 *
 * The Flutter engine owns the PC connection; the service owns the
 * bubble and audio. If the app process is swiped away the engine
 * dies but the service can survive — then [eventSink] is null, mic
 * audio has nowhere to go, and the panel honestly says to open the
 * app. Everything here is null-safe for that case.
 */
object OverlayBridge {

    @Volatile
    var service: OverlayService? = null

    @Volatile
    var eventSink: EventChannel.EventSink? = null

    @Volatile
    var audioUpChannel: BasicMessageChannel<ByteBuffer>? = null

    /**
     * Last PC connection status Dart reported. Kept here, not only
     * in the service, because Dart can report it before the service
     * instance exists (startForegroundService is asynchronous) —
     * the service reads it in onCreate so the panel never claims
     * "Not connected" for a fresh service while Dart is connected.
     */
    @Volatile
    var pcConnected: Boolean = false

    @Volatile
    var pcName: String? = null

    /** Last PC brain state Dart reported (idle/working/thinking/paused). */
    @Volatile
    var brainState: String = "idle"

    @Volatile
    var brainMessage: String? = null

    /** The PC's open question, or null. */
    @Volatile
    var question: String? = null

    @Volatile
    var questionIsYesNo: Boolean = true

    private val mainHandler = Handler(Looper.getMainLooper())

    private var watching = false

    /**
     * Tell Dart the moment the phone changes network. Without this it
     * only notices when a ping goes unanswered.
     */
    fun watchNetwork(context: Context) {
        if (watching) return
        val manager = context.getSystemService(Context.CONNECTIVITY_SERVICE)
            as? ConnectivityManager ?: return
        try {
            manager.registerDefaultNetworkCallback(
                object : ConnectivityManager.NetworkCallback() {
                    // Called at once for the network that is already
                    // there; only a change is news.
                    private var current: Network? = null
                    private var known = false

                    override fun onAvailable(network: Network) {
                        if (known && network != current) emit(mapOf("event" to "networkChanged"))
                        current = network
                        known = true
                    }

                    override fun onLost(network: Network) {
                        if (network != current) return
                        current = null
                        emit(mapOf("event" to "networkChanged"))
                    }
                },
            )
            watching = true
        } catch (_: RuntimeException) {
            // Missing permission or too many callbacks: the ping
            // watchdog still finds a dead connection.
        }
    }

    /** Send a state/action event to Dart (main thread). */
    fun emit(event: Map<String, Any?>) {
        val sink = eventSink ?: return
        mainHandler.post {
            try {
                sink.success(event)
            } catch (_: Exception) {
                // Engine went away mid-send; service keeps running.
            }
        }
    }

    /** Send one mic PCM chunk to Dart (main thread). */
    fun sendMicChunk(pcm: ByteArray) {
        val channel = audioUpChannel ?: return
        // Flutter only takes a direct buffer, and sends what lies
        // before its position: written to, and not rewound. With
        // ByteBuffer.wrap every chunk arrived empty.
        val buffer = ByteBuffer.allocateDirect(pcm.size)
        buffer.put(pcm)
        mainHandler.post {
            try {
                channel.send(buffer)
            } catch (_: Exception) {
            }
        }
    }

    val dartConnected: Boolean get() = eventSink != null
}
