package io.github.qwerpik.glassmail

import android.app.Activity
import android.content.Intent
import android.graphics.Color
import android.net.Uri
import android.provider.OpenableColumns
import android.util.Base64
import androidx.core.content.FileProvider
import app.tauri.annotation.Command
import app.tauri.annotation.InvokeArg
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Invoke
import app.tauri.plugin.JSArray
import app.tauri.plugin.JSObject
import app.tauri.plugin.Plugin
import java.io.File
import java.security.KeyStore
import javax.net.ssl.TrustManagerFactory
import javax.net.ssl.X509TrustManager

@TauriPlugin
class PlatformPlugin(private val activity: Activity) : Plugin(activity) {
    @InvokeArg
    class AccountArgs { lateinit var address: String }

    @InvokeArg
    class PasswordArgs {
        lateinit var address: String
        lateinit var password: String
    }

    @InvokeArg
    class AttachmentArgs { lateinit var path: String }

    @InvokeArg
    class DocumentArgs { lateinit var uri: String }

    @InvokeArg
    class ScheduleArgs {
        var enabled: Boolean = false
        var intervalMinutes: Long = 15
    }

    @InvokeArg
    class SystemBarsArgs {
        lateinit var top: String
        lateinit var bottom: String
        var darkIcons: Boolean = false
    }

    @Command
    fun storePassword(invoke: Invoke) {
        try {
            val args = invoke.parseArgs(PasswordArgs::class.java)
            CredentialStore.storePassword(activity, args.address, args.password)
            invoke.resolve()
        } catch (_: Exception) {
            invoke.reject("Couldn't save the password with Android Keystore")
        }
    }

    @Command
    fun readPassword(invoke: Invoke) {
        try {
            val address = invoke.parseArgs(AccountArgs::class.java).address
            val password = CredentialStore.readPassword(activity, address)
            invoke.resolve(JSObject().put("password", password))
        } catch (_: Exception) {
            invoke.reject("Couldn't read the password from Android Keystore")
        }
    }

    @Command
    fun scheduleBackgroundCheck(invoke: Invoke) {
        try {
            val args = invoke.parseArgs(ScheduleArgs::class.java)
            MailCheckScheduler.sync(activity.applicationContext, args.enabled, args.intervalMinutes)
            invoke.resolve()
        } catch (_: Exception) {
            invoke.reject("Couldn't schedule background mail check")
        }
    }

    @Command
    fun setSystemBars(invoke: Invoke) {
        try {
            val args = invoke.parseArgs(SystemBarsArgs::class.java)
            val top = parseCssColor(args.top)
            val bottom = parseCssColor(args.bottom)
            activity.runOnUiThread {
                (activity as? MainActivity)?.applySystemBars(top, bottom, args.darkIcons)
            }
            invoke.resolve()
        } catch (_: Exception) {
            invoke.reject("Couldn't update the system bars")
        }
    }

    @Command
    fun documentName(invoke: Invoke) {
        try {
            val uri = Uri.parse(invoke.parseArgs(DocumentArgs::class.java).uri)
            val name = activity.contentResolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)
                ?.use { cursor -> if (cursor.moveToFirst()) cursor.getString(0) else null }
            invoke.resolve(JSObject().put("name", name))
        } catch (_: Exception) {
            invoke.reject("Couldn't read the document name")
        }
    }

    @Command
    fun trustRoots(invoke: Invoke) {
        try {
            val factory = TrustManagerFactory.getInstance(TrustManagerFactory.getDefaultAlgorithm())
            factory.init(null as KeyStore?)
            val roots = JSArray()
            factory.trustManagers.filterIsInstance<X509TrustManager>().forEach { manager ->
                manager.acceptedIssuers.forEach { certificate -> roots.put(Base64.encodeToString(certificate.encoded, Base64.NO_WRAP)) }
            }
            invoke.resolve(JSObject().put("roots", roots))
        } catch (_: Exception) {
            invoke.reject("Couldn't load Android's trusted certificates")
        }
    }

    @Command
    fun openAttachment(invoke: Invoke) {
        try {
            val file = File(invoke.parseArgs(AttachmentArgs::class.java).path)
            val uri = FileProvider.getUriForFile(activity, "${activity.packageName}.fileprovider", file)
            val intent = Intent(Intent.ACTION_VIEW).apply {
                setDataAndType(uri, activity.contentResolver.getType(uri) ?: "application/octet-stream")
                addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
            }
            activity.startActivity(intent)
            invoke.resolve()
        } catch (_: Exception) {
            invoke.reject("Couldn't open the attachment. Save a copy to use another app.")
        }
    }

    private fun parseCssColor(raw: String): Int {
        val text = raw.trim()
        if (text.startsWith("#") && text.length == 4) {
            val r = text[1]
            val g = text[2]
            val b = text[3]
            return Color.parseColor("#$r$r$g$g$b$b")
        }
        if (text.startsWith("rgb(") || text.startsWith("rgba(")) {
            val inner = text.substringAfter('(').substringBeforeLast(')').split(',')
            if (inner.size == 3 || inner.size == 4) {
                val r = inner[0].trim().toFloat().toInt().coerceIn(0, 255)
                val g = inner[1].trim().toFloat().toInt().coerceIn(0, 255)
                val b = inner[2].trim().toFloat().toInt().coerceIn(0, 255)
                val a = if (inner.size == 4) (inner[3].trim().toFloat().coerceIn(0f, 1f) * 255f).toInt() else 255
                return Color.argb(a, r, g, b)
            }
        }
        return Color.parseColor(text)
    }
}
