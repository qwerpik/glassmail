package io.github.qwerpik.glassmail

import android.app.Activity
import android.content.Intent
import android.net.Uri
import android.provider.OpenableColumns
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import android.util.AtomicFile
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
import java.security.MessageDigest
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec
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

    private val keyAlias = "glassmail-passwords"
    private val cipherName = "AES/GCM/NoPadding"

    private fun keyStore() = KeyStore.getInstance("AndroidKeyStore").apply { load(null) }

    private fun createKey(): SecretKey {
        val generator = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, "AndroidKeyStore")
        generator.init(KeyGenParameterSpec.Builder(keyAlias, KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT)
            .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
            .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
            .setKeySize(256)
            .build())
        return generator.generateKey()
    }

    private fun passwordFile(address: ByteArray): AtomicFile {
        val name = MessageDigest.getInstance("SHA-256").digest(address).joinToString("") { "%02x".format(it) }
        val dir = File(activity.noBackupFilesDir, "credentials")
        return AtomicFile(File(dir, name))
    }

    @Synchronized
    @Command
    fun storePassword(invoke: Invoke) {
        try {
            val args = invoke.parseArgs(PasswordArgs::class.java)
            val address = args.address.toByteArray()
            val key = keyStore().getKey(keyAlias, null) as? SecretKey ?: createKey()
            val cipher = Cipher.getInstance(cipherName)
            cipher.init(Cipher.ENCRYPT_MODE, key)
            cipher.updateAAD(address)
            val encrypted = cipher.doFinal(args.password.toByteArray())
            val file = passwordFile(address)
            val output = file.startWrite()
            try {
                output.write(cipher.iv.size)
                output.write(cipher.iv)
                output.write(encrypted)
                file.finishWrite(output)
            } catch (error: Exception) {
                file.failWrite(output)
                throw error
            }
            invoke.resolve()
        } catch (_: Exception) {
            invoke.reject("Couldn't save the password with Android Keystore")
        }
    }

    @Synchronized
    @Command
    fun readPassword(invoke: Invoke) {
        try {
            val address = invoke.parseArgs(AccountArgs::class.java).address.toByteArray()
            val stored = passwordFile(address).readFully()
            val key = keyStore().getKey(keyAlias, null) as SecretKey
            val ivEnd = 1 + stored[0].toUByte().toInt()
            val cipher = Cipher.getInstance(cipherName)
            cipher.init(Cipher.DECRYPT_MODE, key, GCMParameterSpec(128, stored.copyOfRange(1, ivEnd)))
            cipher.updateAAD(address)
            val password = cipher.doFinal(stored, ivEnd, stored.size - ivEnd).toString(Charsets.UTF_8)
            invoke.resolve(JSObject().put("password", password))
        } catch (_: Exception) {
            invoke.reject("Couldn't read the password from Android Keystore")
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
