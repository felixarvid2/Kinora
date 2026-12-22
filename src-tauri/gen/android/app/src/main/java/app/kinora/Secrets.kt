package app.kinora

import android.content.Context
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import android.util.Base64
import java.security.KeyStore
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

/**
 * Passwords for shares and servers, encrypted with a key that never leaves the
 * phone's keystore. Kinora is left out of backups: another phone could not
 * read this file.
 */
class Secrets(context: Context) {
  private val file = context.getSharedPreferences("secrets", Context.MODE_PRIVATE)

  @Synchronized
  fun set(name: String, value: String) {
    val cipher = Cipher.getInstance(MODE).apply {
      init(Cipher.ENCRYPT_MODE, key())
      updateAAD(name.toByteArray())
    }
    val sealed = cipher.iv + cipher.doFinal(value.toByteArray())
    check(file.edit().putString(name, Base64.encodeToString(sealed, Base64.NO_WRAP)).commit()) {
      "the password could not be saved"
    }
  }

  @Synchronized
  fun get(name: String): String? {
    val sealed = Base64.decode(file.getString(name, null) ?: return null, Base64.NO_WRAP)
    val cipher = Cipher.getInstance(MODE).apply {
      init(Cipher.DECRYPT_MODE, key(), GCMParameterSpec(128, sealed, 0, IV))
      updateAAD(name.toByteArray())
    }
    return String(cipher.doFinal(sealed, IV, sealed.size - IV))
  }

  @Synchronized
  fun delete(name: String) {
    file.edit().remove(name).commit()
  }

  private fun key(): SecretKey {
    val store = KeyStore.getInstance(STORE).apply { load(null) }
    (store.getKey(ALIAS, null) as? SecretKey)?.let { return it }
    return KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, STORE).run {
      init(
        KeyGenParameterSpec.Builder(ALIAS, KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT)
          .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
          .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
          .setKeySize(256)
          .build(),
      )
      generateKey()
    }
  }

  private companion object {
    const val STORE = "AndroidKeyStore"
    const val ALIAS = "kinora-passwords"
    const val MODE = "AES/GCM/NoPadding"
    const val IV = 12
  }
}
