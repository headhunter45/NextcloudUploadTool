package me.majinnaibu.nextcloudfoldersync.data

import java.io.File
import javax.crypto.AEADBadTagException
import javax.crypto.SecretKey
import javax.crypto.spec.SecretKeySpec
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertThrows
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder

/** Uses an ordinary key; the device test covers the Android Keystore. */
class EncryptedSecretStoreTest {
    @get:Rule
    val temp = TemporaryFolder()

    private val directory by lazy { File(temp.root, "secrets") }

    private fun store(key: Byte = 1): EncryptedSecretStore {
        val secretKey: SecretKey = SecretKeySpec(ByteArray(32) { key }, "AES")
        return EncryptedSecretStore(directory) { secretKey }
    }

    @Test
    fun storesReplacesAndDeletes() {
        val store = store()
        assertNull(store.get("tom@cloud"))
        store.set("tom@cloud", "first")
        store.set("tom@cloud", "pässword")
        store.set("../other/account", "x")
        assertEquals("pässword", store().get("tom@cloud"))
        assertEquals("x", store.get("../other/account"))
        assertEquals(2, directory.list()!!.size)

        store.delete("tom@cloud")
        store.delete("tom@cloud")
        assertNull(store.get("tom@cloud"))
    }

    @Test
    fun filesRevealNothingAndCannotBeSwapped() {
        val store = store()
        store.set("tom@cloud", "app-password")
        val tom = directory.listFiles()!!.single()
        assertFalse("app-password" in tom.readText(Charsets.ISO_8859_1))
        assertFalse("tom" in tom.name)

        store.set("eve@cloud", "other")
        val eve = directory.listFiles()!!.single { it != tom }
        tom.copyTo(eve, overwrite = true)
        assertThrows(AEADBadTagException::class.java) { store.get("eve@cloud") }
    }

    @Test
    fun aLostKeyIsAnErrorUntilThePasswordIsStoredAgain() {
        store(key = 1).set("tom@cloud", "app-password")
        val store = store(key = 2)
        assertThrows(AEADBadTagException::class.java) { store.get("tom@cloud") }
        store.set("tom@cloud", "new")
        assertEquals("new", store.get("tom@cloud"))
    }
}
