package com.muselab.linkprobe.dev

import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import android.util.AtomicFile
import java.io.File
import java.security.KeyStore
import java.security.SecureRandom
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

private const val ALIAS = "link-probe.dev.v1"
private const val PROVIDER = "AndroidKeyStore"
private const val TRANSFORM = "AES/GCM/NoPadding"

@androidx.annotation.Keep
class ProbeVault(dir: File) {
    private val file = AtomicFile(File(dir, "probe-v1.bin"))
    private fun store() = KeyStore.getInstance(PROVIDER).apply { load(null) }

    // Provision only on an explicit start with both halves absent. A partial
    // write, key invalidation or failed unwrap requires resetting the probe.
    @Synchronized fun prepare() {
        val present = store().containsAlias(ALIAS)
        check(file.baseFile.exists() == present)
        if (present) return
        val key = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, PROVIDER).run {
            init(KeyGenParameterSpec.Builder(ALIAS, KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT)
                .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
                .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
                .setKeySize(256).build())
            generateKey()
        }
        val cipher = Cipher.getInstance(TRANSFORM)
        cipher.init(Cipher.ENCRYPT_MODE, key)
        check(cipher.iv.size == 12)
        val seed = ByteArray(32)
        val wrapped = try {
            SecureRandom().nextBytes(seed)
            cipher.doFinal(seed)
        } finally {
            seed.fill(0)
        }
        val output = file.startWrite()
        try {
            output.write(cipher.iv)
            output.write(wrapped)
            file.finishWrite(output)
        } catch (e: Exception) {
            file.failWrite(output)
            throw e
        }
    }

    @Synchronized fun readSeed(): ByteArray {
        val bytes = file.readFully()
        check(bytes.size == 12 + 32 + 16)
        val key = store().getKey(ALIAS, null) as SecretKey
        return Cipher.getInstance(TRANSFORM).run {
            init(Cipher.DECRYPT_MODE, key, GCMParameterSpec(128, bytes, 0, 12))
            doFinal(bytes, 12, bytes.size - 12)
        }
    }
}
