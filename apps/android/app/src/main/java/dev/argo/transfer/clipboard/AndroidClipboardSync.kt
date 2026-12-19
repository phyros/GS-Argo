package dev.argo.transfer.clipboard

import android.content.ClipData
import android.content.ClipDescription
import android.content.ClipboardManager
import android.content.Context
import android.os.Build
import android.os.Handler
import android.os.Looper

class AndroidClipboardSync(private val context: Context) {
    private val mainHandler = Handler(Looper.getMainLooper())
    private val cm: ClipboardManager?
        get() = context.getSystemService(Context.CLIPBOARD_SERVICE) as? ClipboardManager

    @Volatile
    private var lastWrittenText: String? = null
    private var listener: ClipboardManager.OnPrimaryClipChangedListener? = null

    fun isSensitiveClip(clip: ClipData): Boolean {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            return clip.description.extras?.getBoolean(ClipDescription.EXTRA_IS_SENSITIVE, false) == true
        }
        return false
    }

    fun writeClipboard(text: String) {
        synchronized(this) {
            lastWrittenText = text
        }
        mainHandler.post {
            runCatching {
                cm?.setPrimaryClip(ClipData.newPlainText("Argo Sync", text))
            }
        }
    }

    fun readClipboard(skipSensitive: Boolean = true): String? {
        return runCatching {
            val clip = cm?.primaryClip ?: return null
            if (clip.itemCount == 0) return null
            if (skipSensitive && isSensitiveClip(clip)) return null
            val text = clip.getItemAt(0)?.coerceToText(context)?.toString() ?: return null
            text.takeIf { it.isNotEmpty() && it.toByteArray(Charsets.UTF_8).size <= 1024 * 1024 }
        }.getOrNull()
    }

    fun checkClipboardNow(onLocalChanged: (String) -> Unit) {
        mainHandler.post {
            val text = readClipboard(skipSensitive = true) ?: return@post
            val isEcho = synchronized(this) { lastWrittenText == text }
            if (isEcho) return@post
            synchronized(this) {
                lastWrittenText = text
            }
            onLocalChanged(text)
        }
    }

    fun startListening(onLocalChanged: (String) -> Unit) {
        mainHandler.post {
            if (listener != null) return@post
            val l = ClipboardManager.OnPrimaryClipChangedListener {
                val text = readClipboard(skipSensitive = true) ?: return@OnPrimaryClipChangedListener
                val isEcho = synchronized(this) { lastWrittenText == text }
                if (isEcho) return@OnPrimaryClipChangedListener
                synchronized(this) {
                    lastWrittenText = text
                }
                onLocalChanged(text)
            }
            listener = l
            runCatching { cm?.addPrimaryClipChangedListener(l) }
        }
    }

    fun stopListening() {
        val l = listener ?: return
        listener = null
        mainHandler.post {
            runCatching { cm?.removePrimaryClipChangedListener(l) }
        }
    }
}
