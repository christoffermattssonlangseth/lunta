package app.lunta.data

import android.content.Context
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import uniffi.lunta_core.SecretRead
import uniffi.lunta_core.SecretVault
import java.io.File
import java.security.KeyStore
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

/**
 * The Google sign-in (Drive's tokens), encrypted with an AES key that lives in the Android Keystore
 * and never leaves it: [file] holds only the encrypted tokens (a version byte, the 12-byte GCM
 * nonce, then the ciphertext and tag), in the app's no-backup folder. The core's VaultTokenStore
 * keeps the tokens here and moves the old plain google-tokens.json in, deleting it only once this
 * gives the tokens back (core/src/drive/vault.rs).
 *
 * [key] gives the key (made on first use); the unit test (TokenVaultTest) passes a software key.
 */
class TokenVault(private val file: File, private val key: () -> SecretKey) : SecretVault {

    override fun read(): SecretRead = try {
        if (!file.exists()) SecretRead(null, null)
        else SecretRead(open(file.readBytes()), null)
    } catch (e: Exception) {
        SecretRead(null, e.message ?: e.javaClass.simpleName)
    }

    override fun write(value: String): String? = try {
        val bytes = seal(value)
        val tmp = File(file.path + ".tmp")
        tmp.writeBytes(bytes)
        if (!tmp.renameTo(file)) { tmp.delete(); throw Exception("couldn't save the sign-in") }
        null
    } catch (e: Exception) {
        e.message ?: e.javaClass.simpleName
    }

    override fun delete(): String? {
        if (file.exists() && !file.delete()) return "couldn't remove the sign-in"
        return null
    }

    private fun seal(value: String): ByteArray {
        val c = Cipher.getInstance(TRANSFORMATION)
        c.init(Cipher.ENCRYPT_MODE, key())   // the Keystore picks the nonce
        val ct = c.doFinal(value.toByteArray(Charsets.UTF_8))
        val iv = c.iv
        require(iv.size == IV_BYTES) { "unexpected nonce" }
        return byteArrayOf(VERSION) + iv + ct
    }

    private fun open(blob: ByteArray): String {
        if (blob.size < 1 + IV_BYTES + 16 || blob[0] != VERSION) throw Exception("the saved sign-in isn't readable")
        val c = Cipher.getInstance(TRANSFORMATION)
        c.init(Cipher.DECRYPT_MODE, key(), GCMParameterSpec(128, blob, 1, IV_BYTES))
        return String(c.doFinal(blob, 1 + IV_BYTES, blob.size - 1 - IV_BYTES), Charsets.UTF_8)
    }

    companion object {
        private const val VERSION: Byte = 1
        private const val IV_BYTES = 12
        private const val TRANSFORMATION = "AES/GCM/NoPadding"
        private const val ALIAS = "lunta-google-sign-in"

        /** The app's vault: noBackupFilesDir/google-tokens.enc, with its key in the Android Keystore. */
        fun forApp(context: Context): TokenVault =
            TokenVault(File(context.noBackupFilesDir, "google-tokens.enc")) { keystoreKey(ALIAS) }

        /** An API key for Explain (Explanations.kt), one per service: noBackupFilesDir/explain-keys/, named
         *  by a hash of the service, with its own key in the Android Keystore. */
        fun forExplanation(context: Context, service: String): TokenVault {
            val name = java.security.MessageDigest.getInstance("SHA-256").digest(service.toByteArray(Charsets.UTF_8))
                .joinToString("") { "%02x".format(it) }.take(32)
            val dir = File(context.noBackupFilesDir, "explain-keys").apply { mkdirs() }
            return TokenVault(File(dir, "$name.enc")) { keystoreKey(EXPLAIN_ALIAS) }
        }

        private const val EXPLAIN_ALIAS = "lunta-explain-keys"

        @Synchronized
        private fun keystoreKey(alias: String): SecretKey {
            val ks = KeyStore.getInstance("AndroidKeyStore").apply { load(null) }
            (ks.getKey(alias, null) as? SecretKey)?.let { return it }
            val gen = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, "AndroidKeyStore")
            gen.init(
                KeyGenParameterSpec.Builder(alias, KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT)
                    .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
                    .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
                    .setKeySize(256)
                    .build()
            )
            return gen.generateKey()
        }
    }
}
