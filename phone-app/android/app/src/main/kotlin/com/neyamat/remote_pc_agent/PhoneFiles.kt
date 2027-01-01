package com.neyamat.remote_pc_agent

import android.app.Activity
import android.content.ClipData
import android.content.ClipDescription
import android.content.ClipboardManager
import android.content.ContentValues
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Build
import android.os.Environment
import android.os.Handler
import android.os.Looper
import android.provider.MediaStore
import android.provider.OpenableColumns
import android.webkit.MimeTypeMap
import io.flutter.plugin.common.BinaryMessenger
import io.flutter.plugin.common.MethodCall
import io.flutter.plugin.common.MethodChannel
import java.io.InputStream
import java.io.OutputStream
import java.util.concurrent.Executors

/**
 * Channel "remote_pc_agent/files" (lib/services/phone_files.dart):
 * files to and from the PC, the clipboard, and what the app was opened
 * with. Nothing here talks to the network; Dart does.
 */
class PhoneFiles(
    private val activity: Activity,
    messenger: BinaryMessenger,
) : MethodChannel.MethodCallHandler {

    private val channel = MethodChannel(messenger, "remote_pc_agent/files")
    private val main = Handler(Looper.getMainLooper())

    /** One thread, so the pieces of a file stay in order. */
    private val disk = Executors.newSingleThreadExecutor()

    // Only the disk thread touches these.
    private class Reading(val stream: InputStream, var at: Long)
    private val reading = HashMap<String, Reading>()
    private val writing = HashMap<String, OutputStream>()

    private var opened: Map<String, Any?>? = null
    private var waiting: MethodChannel.Result? = null
    private var saveName: String? = null
    private var lastClipAt = 0L

    init {
        channel.setMethodCallHandler(this)
    }

    fun close() {
        channel.setMethodCallHandler(null)
        disk.execute {
            reading.values.forEach { quietly { it.stream.close() } }
            writing.values.forEach { quietly { it.close() } }
            reading.clear()
            writing.clear()
        }
        disk.shutdown()
    }

    override fun onMethodCall(call: MethodCall, result: MethodChannel.Result) {
        val uri = call.argument<String>("uri")?.let(Uri::parse)
        when (call.method) {
            "takeOpened" -> {
                result.success(opened)
                opened = null
            }
            "pick" -> ask(
                result,
                REQUEST_PICK,
                Intent(Intent.ACTION_OPEN_DOCUMENT)
                    .addCategory(Intent.CATEGORY_OPENABLE)
                    .putExtra(Intent.EXTRA_ALLOW_MULTIPLE, true)
                    .setType("*/*"),
            )
            "read" -> onDisk(result) {
                read(
                    uri!!,
                    (call.argument<Number>("offset")!!).toLong(),
                    call.argument<Int>("length")!!,
                )
            }
            "letGo" -> onDisk(result) {
                reading.remove(uri.toString())?.stream?.close()
                null
            }
            "create" -> create(call.argument<String>("name") ?: "File", result)
            "write" -> onDisk(result) {
                val out = writing.getOrPut(uri.toString()) {
                    activity.contentResolver.openOutputStream(uri!!, "w")!!
                }
                out.write(call.argument<ByteArray>("data")!!)
                true
            }
            "finish" -> onDisk(result) {
                finish(uri!!, call.argument<Boolean>("keep") == true)
            }
            "open" -> result.success(open(uri))
            "copiedText" -> copiedText(result, tries = 5)
            "copyText" -> {
                clipboard().setPrimaryClip(
                    ClipData.newPlainText("SayDesk", call.argument<String>("text") ?: ""),
                )
                lastClipAt = clipTime()
                result.success(null)
            }
            "showButtons" -> {
                PadWidget.setButtons(
                    activity,
                    call.argument<List<String>>("ids") ?: emptyList(),
                    call.argument<List<String>>("names") ?: emptyList(),
                )
                result.success(null)
            }
            else -> result.notImplemented()
        }
    }

    // --- What the app was opened with ---

    /** Something shared to the app, or a tap on the widget. */
    fun take(intent: Intent?) {
        intent ?: return
        when {
            intent.action == Intent.ACTION_SEND -> {
                @Suppress("DEPRECATION")
                val stream = intent.getParcelableExtra<Uri>(Intent.EXTRA_STREAM)
                val text = intent.getStringExtra(Intent.EXTRA_TEXT)
                if (stream != null) {
                    share(listOf(stream))
                } else if (!text.isNullOrBlank()) {
                    tell(mapOf("text" to text.take(20_000)))
                }
            }
            intent.action == Intent.ACTION_SEND_MULTIPLE -> {
                @Suppress("DEPRECATION")
                share(intent.getParcelableArrayListExtra<Uri>(Intent.EXTRA_STREAM).orEmpty())
            }
            // Any app can start this activity; only the widget knows the token.
            PadWidget.isOurs(activity, intent) -> tell(
                mapOf(
                    "open" to intent.getStringExtra(PadWidget.OPEN),
                    "button" to intent.getStringExtra(PadWidget.BUTTON),
                ),
            )
        }
    }

    private fun share(uris: List<Uri>) = describe(uris.take(MOST)) { files ->
        if (files.isNotEmpty()) tell(mapOf("files" to files))
    }

    private fun tell(what: Map<String, Any?>) {
        opened = what
        channel.invokeMethod("opened", null)
    }

    // --- Choosing ---

    private fun ask(result: MethodChannel.Result, code: Int, intent: Intent) {
        waiting?.success(null)
        waiting = result
        try {
            @Suppress("DEPRECATION")
            activity.startActivityForResult(intent, code)
        } catch (_: RuntimeException) {
            waiting = null
            result.success(null)
        }
    }

    /** True when the answer was for this class. */
    fun onResult(code: Int, resultCode: Int, data: Intent?): Boolean {
        if (code != REQUEST_PICK && code != REQUEST_SAVE) return false
        val result = waiting ?: return true
        waiting = null
        val answer = data?.takeIf { resultCode == Activity.RESULT_OK }
        // Several come as a clip, one as the address itself.
        val several = answer?.clipData
        val uris = if (several != null) {
            (0 until several.itemCount).mapNotNull { several.getItemAt(it).uri }
        } else {
            listOfNotNull(answer?.data)
        }
        when {
            uris.isEmpty() -> result.success(null)
            code == REQUEST_SAVE -> result.success(uris.first().toString())
            else -> describe(uris.take(MOST)) { result.success(it) }
        }
        return true
    }

    /** Name and size of each; the ones that cannot be read are left out. */
    private fun describe(uris: List<Uri>, then: (List<Map<String, Any?>>) -> Unit) {
        disk.execute {
            val files = uris.mapNotNull { uri -> quietly { describe(uri) } }
            main.post { then(files) }
        }
    }

    private fun describe(uri: Uri): Map<String, Any?>? {
        // A "file:" address could point into this app's own folder, and
        // so could one of this app's own addresses.
        if (uri.scheme != "content") return null
        if (uri.authority.orEmpty().startsWith(activity.packageName)) return null
        var name: String? = null
        var size = -1L
        activity.contentResolver.query(uri, null, null, null, null)?.use { row ->
            if (row.moveToFirst()) {
                val n = row.getColumnIndex(OpenableColumns.DISPLAY_NAME)
                val s = row.getColumnIndex(OpenableColumns.SIZE)
                if (n >= 0) name = row.getString(n)
                if (s >= 0 && !row.isNull(s)) size = row.getLong(s)
            }
        }
        if (size < 0) size = count(uri)
        return mapOf("uri" to uri.toString(), "name" to name, "size" to size)
    }

    /** Some apps share a stream and do not say how long it is. */
    private fun count(uri: Uri): Long {
        var total = 0L
        activity.contentResolver.openInputStream(uri)!!.use { stream ->
            val piece = ByteArray(64 * 1024)
            var got = stream.read(piece)
            while (got >= 0) {
                total += got
                got = stream.read(piece)
            }
        }
        return total
    }

    // --- Reading and writing ---

    private fun read(uri: Uri, offset: Long, length: Int): ByteArray? {
        val key = uri.toString()
        var source = reading[key]
        if (source == null || source.at > offset) {
            source?.stream?.close()
            source = Reading(activity.contentResolver.openInputStream(uri)!!, 0)
            reading[key] = source
        }
        while (source.at < offset) {
            val gone = source.stream.skip(offset - source.at)
            if (gone <= 0) return null
            source.at += gone
        }
        val piece = ByteArray(length)
        var filled = 0
        while (filled < length) {
            val got = source.stream.read(piece, filled, length - filled)
            if (got < 0) break
            filled += got
        }
        source.at += filled
        return piece.copyOf(filled)
    }

    private fun create(name: String, result: MethodChannel.Result) {
        val clean = name.substringAfterLast('/').substringAfterLast('\\')
            .filter { it >= ' ' && it !in ":*?\"<>|" }.trimStart('.').take(120)
            .ifBlank { "File" }
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.Q) {
            // Downloads needs a storage permission here; asking where to
            // save needs none.
            ask(
                result,
                REQUEST_SAVE,
                Intent(Intent.ACTION_CREATE_DOCUMENT)
                    .addCategory(Intent.CATEGORY_OPENABLE)
                    .setType(typeOf(clean))
                    .putExtra(Intent.EXTRA_TITLE, clean),
            )
            return
        }
        onDisk(result) {
            val values = ContentValues().apply {
                put(MediaStore.MediaColumns.DISPLAY_NAME, clean)
                put(MediaStore.MediaColumns.MIME_TYPE, typeOf(clean))
                put(MediaStore.MediaColumns.RELATIVE_PATH, Environment.DIRECTORY_DOWNLOADS)
                put(MediaStore.MediaColumns.IS_PENDING, 1)
            }
            activity.contentResolver
                .insert(MediaStore.Downloads.EXTERNAL_CONTENT_URI, values)?.toString()
        }
    }

    private fun finish(uri: Uri, keep: Boolean): Boolean {
        val key = uri.toString()
        if (keep && key !in writing) {
            // An empty file: it was never written to.
            activity.contentResolver.openOutputStream(uri, "w")!!.close()
        }
        writing.remove(key)?.close()
        if (!keep) {
            quietly { activity.contentResolver.delete(uri, null, null) }
        } else if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
            val values = ContentValues().apply { put(MediaStore.MediaColumns.IS_PENDING, 0) }
            activity.contentResolver.update(uri, values, null, null)
        }
        return true
    }

    private fun open(uri: Uri?): Boolean {
        uri ?: return false
        return try {
            activity.startActivity(
                Intent(Intent.ACTION_VIEW)
                    .setDataAndType(uri, activity.contentResolver.getType(uri))
                    .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION),
            )
            true
        } catch (_: RuntimeException) {
            false // no app for this kind of file
        }
    }

    private fun typeOf(name: String): String =
        MimeTypeMap.getSingleton()
            .getMimeTypeFromExtension(name.substringAfterLast('.', "").lowercase())
            ?: "application/octet-stream"

    // --- Clipboard ---

    private fun clipboard() =
        activity.getSystemService(Context.CLIPBOARD_SERVICE) as ClipboardManager

    private fun clipTime(): Long =
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            clipboard().primaryClipDescription?.timestamp ?: 0
        } else {
            0
        }

    private fun copiedText(result: MethodChannel.Result, tries: Int) {
        // Android gives it only to the app in front, which this becomes
        // a moment after it is resumed.
        if (!activity.hasWindowFocus() && tries > 0) {
            main.postDelayed({ copiedText(result, tries - 1) }, 200)
            return
        }
        val about = clipboard().primaryClipDescription
        val time = clipTime()
        // Looking at the clip itself makes Android say "SayDesk pasted…",
        // so only for something new, and never for a password.
        val secret = about?.extras?.getBoolean("android.content.extra.IS_SENSITIVE") == true
        val isText = about?.hasMimeType(ClipDescription.MIMETYPE_TEXT_PLAIN) == true ||
            about?.hasMimeType(ClipDescription.MIMETYPE_TEXT_HTML) == true
        if (!isText || secret || (time != 0L && time == lastClipAt)) {
            result.success(null)
            return
        }
        lastClipAt = time
        val clip = quietly { clipboard().primaryClip }
        result.success(
            clip?.takeIf { it.itemCount > 0 }?.getItemAt(0)?.text?.toString(),
        )
    }

    // --- Helpers ---

    private fun onDisk(result: MethodChannel.Result, work: () -> Any?) {
        disk.execute {
            val answer = quietly(work)
            main.post { result.success(answer) }
        }
    }

    /** Null when it did not work: the other side of the channel says why. */
    private fun <T> quietly(work: () -> T): T? = try {
        work()
    } catch (_: Exception) {
        null
    }

    companion object {
        private const val REQUEST_PICK = 4110
        private const val REQUEST_SAVE = 4111

        /** At once. */
        private const val MOST = 50
    }
}
