package dev.argo.transfer.crypto

import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import uniffi.argo_ffi.FfiException
import uniffi.argo_ffi.FfiKeyStore
import java.io.File
import java.security.KeyStore
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

class AndroidKeyStoreProvider(private val dataDir: File) : FfiKeyStore {

    companion object {
        private const val ANDROID_KEYSTORE = "AndroidKeyStore"
        private const val KEY_ALIAS = "argo_identity_wrap_key"
        private const val TRANSFORMATION = "AES/GCM/NoPadding"
        private const val IV_LEN = 12
        private const val TAG_BITS = 128
    }

    private val keyFile: File
        get() = File(dataDir, "identity.key.enc")

    private fun getOrCreateMasterKey(): SecretKey {
        val ks = KeyStore.getInstance(ANDROID_KEYSTORE).apply { load(null) }
        val existing = ks.getKey(KEY_ALIAS, null) as? SecretKey
        if (existing != null) return existing

        val gen = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, ANDROID_KEYSTORE)
        val spec = KeyGenParameterSpec.Builder(
            KEY_ALIAS,
            KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT
        )
            .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
            .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
            .setKeySize(256)
            .build()
        gen.init(spec)
        return gen.generateKey()
    }

    override fun loadPrivateKey(): ByteArray? {
        if (!keyFile.exists()) return null
        return try {
            val raw = keyFile.readBytes()
            if (raw.size <= IV_LEN) return null
            val iv = raw.copyOfRange(0, IV_LEN)
            val cipherBytes = raw.copyOfRange(IV_LEN, raw.size)
            val cipher = Cipher.getInstance(TRANSFORMATION)
            cipher.init(
                Cipher.DECRYPT_MODE,
                getOrCreateMasterKey(),
                GCMParameterSpec(TAG_BITS, iv)
            )
            cipher.doFinal(cipherBytes)
        } catch (t: Throwable) {
            throw FfiException.Message("Failed to unwrap identity key: ${t.message}")
        }
    }

    override fun savePrivateKey(pkcs8Der: ByteArray) {
        try {
            dataDir.mkdirs()
            val cipher = Cipher.getInstance(TRANSFORMATION)
            cipher.init(Cipher.ENCRYPT_MODE, getOrCreateMasterKey())
            val encrypted = cipher.doFinal(pkcs8Der)
            val out = ByteArray(cipher.iv.size + encrypted.size)
            System.arraycopy(cipher.iv, 0, out, 0, cipher.iv.size)
            System.arraycopy(encrypted, 0, out, cipher.iv.size, encrypted.size)
            keyFile.writeBytes(out)
        } catch (t: Throwable) {
            throw FfiException.Message("Failed to wrap identity key: ${t.message}")
        }
    }
}
