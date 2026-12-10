package io.github.dhairyavyas.notter

import android.app.Activity
import android.content.Context
import android.hardware.biometrics.BiometricManager
import android.hardware.biometrics.BiometricPrompt
import android.hardware.fingerprint.FingerprintManager
import android.os.Build
import android.os.CancellationSignal
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyPermanentlyInvalidatedException
import android.security.keystore.KeyProperties
import android.util.Base64
import java.security.KeyStore
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

/**
 * Fingerprint unlock for locked notes (Settings → Locked notes; Android 9 and
 * newer, with a fingerprint or other strong biometric set up).
 *
 * The lock password is kept encrypted with an AES key in Android's keystore
 * that can only be used right after the fingerprint check passes (each time),
 * never leaves the phone, and stops working when a new fingerprint is added
 * (then it's turned on again with the password). The encrypted password is in
 * SharedPreferences, which phone backups leave out (backup_rules.xml).
 */
object BiometricUnlock {
    private const val KEY_ALIAS = "notter_lock_biometric"
    private const val PREFS = "notter_biometric"
    private const val KEY_SECRET = "secret"
    private const val KEY_IV = "iv"
    private const val TRANSFORMATION = "AES/GCM/NoPadding"

    /** A fingerprint (or other strong biometric) can be used on this phone now. */
    fun available(context: Context): Boolean {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.P) return false
        return try {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
                val bm = context.getSystemService(BiometricManager::class.java) ?: return false
                bm.canAuthenticate(BiometricManager.Authenticators.BIOMETRIC_STRONG) == BiometricManager.BIOMETRIC_SUCCESS
            } else if (Build.VERSION.SDK_INT == Build.VERSION_CODES.Q) {
                val bm = context.getSystemService(BiometricManager::class.java) ?: return false
                @Suppress("DEPRECATION")
                bm.canAuthenticate() == BiometricManager.BIOMETRIC_SUCCESS
            } else {
                @Suppress("DEPRECATION")
                val fm = context.getSystemService(FingerprintManager::class.java) ?: return false
                @Suppress("DEPRECATION")
                fm.isHardwareDetected && fm.hasEnrolledFingerprints()
            }
        } catch (e: Exception) {
            false
        }
    }

    fun enabled(context: Context): Boolean = prefs(context).contains(KEY_SECRET)

    fun disable(context: Context) {
        prefs(context).edit().clear().commit()
        try {
            keyStore().deleteEntry(KEY_ALIAS)
        } catch (e: Exception) {
            // Nothing to delete.
        }
    }

    /** Keeps `password` for fingerprint unlock, after a fingerprint check. `done(error)`: null when it worked. */
    fun enable(activity: Activity, password: String, done: (String?) -> Unit) {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.P) return done("This phone's Android is too old for fingerprint unlock.")
        val cipher = try {
            disable(activity)
            Cipher.getInstance(TRANSFORMATION).apply { init(Cipher.ENCRYPT_MODE, newKey()) }
        } catch (e: Exception) {
            return done("Fingerprint unlock can't be set up on this phone (${e.message}).")
        }
        prompt(activity, cipher, activity.getString(R.string.biometric_enable_title)) { ok, error ->
            if (!ok) return@prompt done(error)
            try {
                val secret = cipher.doFinal(password.toByteArray(Charsets.UTF_8))
                prefs(activity).edit()
                    .putString(KEY_SECRET, Base64.encodeToString(secret, Base64.NO_WRAP))
                    .putString(KEY_IV, Base64.encodeToString(cipher.iv, Base64.NO_WRAP))
                    .commit()
                done(null)
            } catch (e: Exception) {
                disable(activity)
                done("Fingerprint unlock couldn't be turned on (${e.message}).")
            }
        }
    }

    /**
     * Asks for the fingerprint and gives back the password. `done(password,
     * error)`: both null when the person chose to type the password instead.
     */
    fun unlock(activity: Activity, done: (String?, String?) -> Unit) {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.P || !enabled(activity)) return done(null, null)
        val p = prefs(activity)
        val cipher = try {
            val key = keyStore().getKey(KEY_ALIAS, null) as? SecretKey ?: throw KeyPermanentlyInvalidatedException()
            val iv = Base64.decode(p.getString(KEY_IV, ""), Base64.NO_WRAP)
            Cipher.getInstance(TRANSFORMATION).apply { init(Cipher.DECRYPT_MODE, key, GCMParameterSpec(128, iv)) }
        } catch (e: KeyPermanentlyInvalidatedException) {
            disable(activity)
            return done(null, activity.getString(R.string.biometric_changed))
        } catch (e: Exception) {
            return done(null, "Fingerprint unlock didn't work (${e.message}). Type the password.")
        }
        prompt(activity, cipher, activity.getString(R.string.biometric_unlock_title)) { ok, error ->
            if (!ok) return@prompt done(null, error)
            try {
                val secret = Base64.decode(p.getString(KEY_SECRET, ""), Base64.NO_WRAP)
                done(String(cipher.doFinal(secret), Charsets.UTF_8), null)
            } catch (e: Exception) {
                done(null, "Fingerprint unlock didn't work (${e.message}). Type the password.")
            }
        }
    }

    /** Android's own fingerprint sheet. `done(true, null)` after a match; `(false, null)` when cancelled. */
    private fun prompt(activity: Activity, cipher: Cipher, title: String, done: (Boolean, String?) -> Unit) {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.P) return done(false, null)
        val executor = activity.mainExecutor
        val builder = BiometricPrompt.Builder(activity)
            .setTitle(title)
            .setNegativeButton(activity.getString(R.string.biometric_use_password), executor) { _, _ -> done(false, null) }
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            builder.setAllowedAuthenticators(BiometricManager.Authenticators.BIOMETRIC_STRONG)
        }
        var finished = false
        builder.build().authenticate(
            BiometricPrompt.CryptoObject(cipher),
            CancellationSignal(),
            executor,
            object : BiometricPrompt.AuthenticationCallback() {
                override fun onAuthenticationSucceeded(result: BiometricPrompt.AuthenticationResult) {
                    if (finished) return
                    finished = true
                    done(true, null)
                }

                override fun onAuthenticationError(code: Int, message: CharSequence) {
                    if (finished) return
                    finished = true
                    val cancelled = code == BiometricPrompt.BIOMETRIC_ERROR_USER_CANCELED ||
                        code == BiometricPrompt.BIOMETRIC_ERROR_CANCELED
                    done(false, if (cancelled) null else message.toString())
                }
            },
        )
    }

    private fun newKey(): SecretKey {
        val spec = KeyGenParameterSpec.Builder(KEY_ALIAS, KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT)
            .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
            .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
            .setKeySize(256)
            .setUserAuthenticationRequired(true)
            .setInvalidatedByBiometricEnrollment(true)
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            spec.setUserAuthenticationParameters(0, KeyProperties.AUTH_BIOMETRIC_STRONG)
        }
        return KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, "AndroidKeyStore").run {
            init(spec.build())
            generateKey()
        }
    }

    private fun keyStore(): KeyStore = KeyStore.getInstance("AndroidKeyStore").apply { load(null) }

    private fun prefs(context: Context) = context.getSharedPreferences(PREFS, Context.MODE_PRIVATE)
}
