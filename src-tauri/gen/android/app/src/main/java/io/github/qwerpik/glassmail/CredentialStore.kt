package io.github.qwerpik.glassmail

import android.content.Context
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import android.util.AtomicFile
import java.io.File
import java.security.KeyStore
import java.security.MessageDigest
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

internal object CredentialStore {
    private const val KEY_ALIAS = "glassmail-passwords"
    private const val CIPHER_NAME = "AES/GCM/NoPadding"

    private fun keyStore() = KeyStore.getInstance("AndroidKeyStore").apply { load(null) }

    private fun createKey(): SecretKey {
        val generator = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, "AndroidKeyStore")
        generator.init(
            KeyGenParameterSpec.Builder(
                KEY_ALIAS,
                KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT,
            )
                .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
                .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
                .setKeySize(256)
                .build(),
        )
        return generator.generateKey()
    }

    private fun passwordFile(context: Context, address: ByteArray): AtomicFile {
        val name = MessageDigest.getInstance("SHA-256").digest(address).joinToString("") { "%02x".format(it) }
        val dir = File(context.noBackupFilesDir, "credentials")
        return AtomicFile(File(dir, name))
    }

    @Synchronized
    fun storePassword(context: Context, address: String, password: String) {
        val addressBytes = address.toByteArray()
        val key = keyStore().getKey(KEY_ALIAS, null) as? SecretKey ?: createKey()
        val cipher = Cipher.getInstance(CIPHER_NAME)
        cipher.init(Cipher.ENCRYPT_MODE, key)
        cipher.updateAAD(addressBytes)
        val encrypted = cipher.doFinal(password.toByteArray())
        val file = passwordFile(context, addressBytes)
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
    }

    @Synchronized
    @JvmStatic
    fun readPassword(context: Context, address: String): String {
        val addressBytes = address.toByteArray()
        val stored = passwordFile(context, addressBytes).readFully()
        val key = keyStore().getKey(KEY_ALIAS, null) as SecretKey
        val ivEnd = 1 + stored[0].toUByte().toInt()
        val cipher = Cipher.getInstance(CIPHER_NAME)
        cipher.init(Cipher.DECRYPT_MODE, key, GCMParameterSpec(128, stored.copyOfRange(1, ivEnd)))
        cipher.updateAAD(addressBytes)
        return cipher.doFinal(stored, ivEnd, stored.size - ivEnd).toString(Charsets.UTF_8)
    }
}
