package me.majinnaibu.nextcloudfoldersync

import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import java.util.concurrent.Executors
import me.majinnaibu.nextcloudfoldersync.data.DocumentTreeFs
import org.junit.After
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import uniffi.mobile_ffi.EntryKind
import uniffi.mobile_ffi.LocalFsException

/**
 * Uses the first folder set up in the app, as only a person can give access to one; without
 * one the tests are skipped. Works in a new folder inside it, and deletes that afterwards.
 */
@RunWith(AndroidJUnit4::class)
class DocumentTreeFsTest {
    private val resolver = InstrumentationRegistry.getInstrumentation().targetContext.contentResolver
    private val base = "nut-test-${System.nanoTime()}"
    private lateinit var fs: DocumentTreeFs

    private fun open() = DocumentTreeFs(resolver, resolver.persistedUriPermissions.first().uri)

    @Before
    fun setUp() {
        assumeTrue("no folder is set up", resolver.persistedUriPermissions.isNotEmpty())
        fs = open()
        fs.mkdir(base)
    }

    @After
    fun tearDown() {
        if (::fs.isInitialized) deleteAll(base)
    }

    private fun deleteAll(path: String) {
        if (fs.stat(path)?.kind == EntryKind.FOLDER) fs.list(path).forEach { deleteAll(it.path) }
        fs.delete(path)
    }

    private fun write(path: String, data: ByteArray) {
        val writer = fs.openWrite(path)
        try {
            writer.write(data)
            writer.commit(1_600_000_000)
        } catch (e: LocalFsException) {
            writer.abort()
            throw e
        }
    }

    private fun read(path: String): ByteArray {
        val reader = fs.openRead(path)
        var data = ByteArray(0)
        while (true) {
            val chunk = reader.read(1000u)
            if (chunk.isEmpty()) break
            data += chunk
        }
        reader.closeFile()
        return data
    }

    private fun names(path: String = base) = fs.list(path).map { it.path.removePrefix("$path/") }.sorted()

    @Test
    fun writesReadsAndReplacesFiles() {
        val data = ByteArray(5000) { it.toByte() }
        write("$base/photo.jpg", data)
        assertArrayEquals(data, read("$base/photo.jpg"))
        val entry = fs.stat("$base/photo.jpg")!!
        assertEquals(5000uL, entry.size)
        assertEquals(EntryKind.FILE, entry.kind)
        assertTrue("$entry", entry.mtime!! > 1_600_000_000)
        assertEquals(entry, fs.list(base).single())

        write("$base/photo.jpg", "new".toByteArray())
        assertEquals("new", read("$base/photo.jpg").decodeToString())
        assertEquals(listOf("photo.jpg"), names())

        val writer = fs.openWrite("$base/photo.jpg")
        writer.write("half".toByteArray())
        writer.abort()
        assertEquals("new", read("$base/photo.jpg").decodeToString())
        // Nothing is left behind, or the folder could not be deleted.
        fs.delete("$base/photo.jpg")
        fs.delete(base)
    }

    @Test
    fun keepsNamesExactly() {
        val names = listOf(".hidden", "README", "a b#c%20&.txt", "archive.tar.gz", "photo.JPG", "Ünï 😀.md")
        for (name in names) write("$base/$name", name.toByteArray())
        assertEquals(names.sorted(), names())
        for (name in names) assertEquals(name, read("$base/$name").decodeToString())

        // Android would store this under another name.
        assertThrows(LocalFsException.Other::class.java) { write("$base/what?.txt", ByteArray(1)) }
        assertEquals(names.sorted(), names())
    }

    @Test
    fun managesFolders() {
        fs.mkdir("$base/a/b")
        fs.mkdir("$base/a/b")
        write("$base/a/b/f.txt", ByteArray(1))
        assertEquals(EntryKind.FOLDER, fs.stat("$base/a")!!.kind)
        assertThrows(LocalFsException.Other::class.java) { fs.delete("$base/a") }
        assertEquals(1uL, fs.stat("$base/a/b/f.txt")!!.size)
        assertThrows(LocalFsException.AlreadyExists::class.java) { fs.mkdir("$base/a/b/f.txt") }

        assertNull(fs.stat("$base/nothing/here"))
        fs.delete("$base/nothing")
        assertThrows(LocalFsException.NotFound::class.java) { fs.list("$base/nothing") }
        assertThrows(LocalFsException.NotFound::class.java) { fs.openRead("$base/nothing") }
        assertThrows(LocalFsException.NotFound::class.java) { fs.openWrite("$base/nothing/f") }
    }

    @Test
    fun renamesWithoutReplacing() {
        write("$base/a.txt", "a".toByteArray())
        write("$base/b.txt", "b".toByteArray())
        assertThrows(LocalFsException.AlreadyExists::class.java) { fs.rename("$base/a.txt", "$base/b.txt") }
        fs.rename("$base/a.txt", "$base/c.txt")
        assertEquals(listOf("b.txt", "c.txt"), names())
        assertEquals("a", read("$base/c.txt").decodeToString())
        assertNull(fs.stat("$base/a.txt"))
    }

    @Test
    fun noticesChangesByOtherApps() {
        write("$base/a.txt", "a".toByteArray())
        val other = open()
        other.rename("$base/a.txt", "$base/b.txt")
        assertNull(fs.stat("$base/a.txt"))
        assertEquals("a", read("$base/b.txt").decodeToString())
    }

    @Test
    fun putsBackAFileSetAsideWhenTheAppWasKilled() {
        write("$base/a.txt", "a".toByteArray())
        fs.rename("$base/a.txt", "$base/.nut-tmp-replaced-a.txt")
        assertEquals(listOf("a.txt"), names())

        // Killed later, when the new file was already in place.
        write("$base/old.txt", "old".toByteArray())
        fs.rename("$base/old.txt", "$base/.nut-tmp-replaced-a.txt")
        assertEquals(listOf("a.txt"), names())
        assertEquals("a", read("$base/a.txt").decodeToString())
        assertNull(fs.stat("$base/.nut-tmp-replaced-a.txt"))
    }

    @Test
    fun worksFromSeveralThreads() {
        val pool = Executors.newFixedThreadPool(4)
        val started = System.nanoTime()
        (1..100).map { n -> pool.submit { write("$base/f$n", "$n".toByteArray()) } }.forEach { it.get() }
        pool.shutdown()
        println("DocumentTreeFsTest: 100 files in ${(System.nanoTime() - started) / 1_000_000} ms")
        assertEquals(100, names().size)
        assertTrue((1..100).all { read("$base/f$it").decodeToString() == "$it" })
    }
}
