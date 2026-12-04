package io.github.qwerpik.glassmail

import android.app.Activity
import android.content.Intent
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
}
