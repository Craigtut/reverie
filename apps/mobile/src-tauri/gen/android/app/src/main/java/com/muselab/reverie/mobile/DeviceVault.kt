package com.muselab.reverie.mobile

import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import android.util.AtomicFile
import java.io.File
import java.security.KeyStore
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

private const val PROVIDER = "AndroidKeyStore"
private const val TRANSFORM = "AES/GCM/NoPadding"

// This phone's device-link key, one per installation ID. The 32-byte seed is
// stored encrypted under noBackupFilesDir with an AES-GCM key that never
// leaves the Android Keystore, so neither half survives a backup or a move
// to another phone. Rust calls this from blocking workers (vault/android.rs).
@androidx.annotation.Keep
class DeviceVault(private val dir: File) {
  private fun alias(id: String) = "reverie.device-link.$id"
  private fun file(id: String) = AtomicFile(File(dir, "device-link-$id.bin"))
  private fun store() = KeyStore.getInstance(PROVIDER).apply { load(null) }

  // Null when no readable seed exists. That includes one half alone: a key
  // without a file is left by an interrupted first write and wraps nothing,
  // and a file whose key is gone can never be read again. Rust replaces a
  // missing seed only while nothing is paired, and otherwise offers an
  // explicit reset (reverie-link installation.rs), so a half is never lost
  // silently. A complete pair that fails to read is an error.
  @Synchronized fun read(id: String): ByteArray? {
    val file = file(id)
    if (!file.baseFile.exists() || !store().containsAlias(alias(id))) return null
    val bytes = file.readFully()
    check(bytes.size == 12 + 32 + 16)
    val key = store().getKey(alias(id), null) as SecretKey
    return Cipher.getInstance(TRANSFORM).run {
      init(Cipher.DECRYPT_MODE, key, GCMParameterSpec(128, bytes, 0, 12))
      doFinal(bytes, 12, bytes.size - 12)
    }
  }

  @Synchronized fun write(id: String, seed: ByteArray) {
    require(seed.size == 32)
    val file = file(id)
    val keys = store()
    if (file.baseFile.exists()) {
      // Never replace a complete pair. A file whose key is gone is unreadable.
      check(!keys.containsAlias(alias(id)))
      file.delete()
    }
    // A key left by an interrupted write has no file and wraps nothing.
    if (keys.containsAlias(alias(id))) keys.deleteEntry(alias(id))
    val key = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, PROVIDER).run {
      init(
        KeyGenParameterSpec.Builder(alias(id), KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT)
          .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
          .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
          .setKeySize(256)
          .build()
      )
      generateKey()
    }
    val cipher = Cipher.getInstance(TRANSFORM)
    cipher.init(Cipher.ENCRYPT_MODE, key)
    check(cipher.iv.size == 12)
    val wrapped = cipher.doFinal(seed)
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
}
