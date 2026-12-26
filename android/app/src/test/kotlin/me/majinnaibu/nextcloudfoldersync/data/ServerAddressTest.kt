package me.majinnaibu.nextcloudfoldersync.data

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class ServerAddressTest {
    @Test
    fun recognizesUnencryptedAddresses() {
        assertTrue(isUnencrypted(" HTTP://192.168.1.5"))
        assertFalse(isUnencrypted("https://cloud.example.com"))
        assertFalse(isUnencrypted("cloud.example.com"))
    }
}
