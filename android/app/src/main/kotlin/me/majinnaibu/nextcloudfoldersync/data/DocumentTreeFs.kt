package me.majinnaibu.nextcloudfoldersync.data

import android.content.ContentResolver
import android.database.Cursor
import android.net.Uri
import android.os.ParcelFileDescriptor
import android.provider.DocumentsContract
import android.provider.DocumentsContract.Document
import java.io.FileInputStream
import java.io.FileNotFoundException
import java.io.FileOutputStream
import java.util.UUID
import java.util.concurrent.ConcurrentHashMap
import uniffi.mobile_ffi.EntryKind
import uniffi.mobile_ffi.LocalEntry
import uniffi.mobile_ffi.LocalFileReader
import uniffi.mobile_ffi.LocalFileWriter
import uniffi.mobile_ffi.LocalFs
import uniffi.mobile_ffi.LocalFsException

/**
 * The folder the user picked with `ACTION_OPEN_DOCUMENT_TREE`, for the sync engine.
 *
 * Documents have opaque ids instead of paths, so ids are remembered as folders are listed. A
 * remembered id is only a hint: it is checked before it is relied on.
 */
class DocumentTreeFs(private val resolver: ContentResolver, private val tree: Uri) : LocalFs {
    private val rootId = DocumentsContract.getTreeDocumentId(tree)
    private val ids = ConcurrentHashMap<String, String>()

    private data class Doc(
        val id: String,
        val name: String,
        val mimeType: String,
        val size: Long,
        val modified: Long?,
        val flags: Int,
    ) {
        val isFolder get() = mimeType == Document.MIME_TYPE_DIR
        val isVirtual get() = flags and Document.FLAG_VIRTUAL_DOCUMENT != 0

        fun entry(path: String) = LocalEntry(
            path,
            if (isFolder) EntryKind.FOLDER else EntryKind.FILE,
            if (isFolder) 0uL else size.coerceAtLeast(0).toULong(),
            modified?.let { Math.floorDiv(it, 1000L) },
        )
    }

    // --- LocalFs ---

    override fun list(dir: String): List<LocalEntry> = translatingErrors {
        val folder = find(dir) ?: throw LocalFsException.NotFound()
        var children = children(folder.id)
        if (children.any { it.name.startsWith(REPLACED_PREFIX) }) {
            synchronized(replacing) { restoreReplaced(children(folder.id)) }
            children = children(folder.id)
        }
        val listed = children
            .filter { !it.isVirtual && '/' !in it.name && !it.name.startsWith(TEMP_PREFIX) }
        listed.groupBy { it.name }.values.find { it.size > 1 }?.let {
            // Some storage apps allow this, but then a path does not say which file is meant.
            throw LocalFsException.Other("The folder has more than one \"${it[0].name}\"")
        }
        listed.map { doc ->
            val path = join(dir, doc.name)
            ids[path] = doc.id
            doc.entry(path)
        }
    }

    override fun stat(path: String): LocalEntry? = translatingErrors { find(path)?.entry(path) }

    override fun openRead(path: String): LocalFileReader = translatingErrors {
        val input = ParcelFileDescriptor.AutoCloseInputStream(open(require(path).id, "r"))
        Reader(input)
    }

    override fun openWrite(path: String): LocalFileWriter = translatingErrors {
        val folder = require(parent(path))
        Writer(path, folder.id, create(folder.id, FILE_TYPE, TEMP_PREFIX + UUID.randomUUID()))
    }

    override fun delete(path: String): Unit = translatingErrors {
        val doc = find(path) ?: return@translatingErrors
        // Deleting a folder document would delete everything in it.
        if (doc.isFolder && children(doc.id).isNotEmpty()) {
            throw LocalFsException.Other("The folder is not empty")
        }
        delete(doc)
        forget(path)
    }

    override fun mkdir(path: String): Unit = translatingErrors {
        // The user picked the root; if it is gone, only they can choose another.
        val existing = find(path)
        if (existing == null) {
            if (path.isEmpty()) throw LocalFsException.NotFound()
            mkdir(parent(path))
            val folder = create(require(parent(path)).id, Document.MIME_TYPE_DIR, name(path))
            ids[path] = folder.id
        } else if (!existing.isFolder) {
            throw LocalFsException.AlreadyExists()
        }
    }

    /**
     * Does nothing: Android offers no way to do this in a picked folder, where the files belong
     * to another app. Sync remembers the time a file really got, so it is not taken for changed.
     */
    override fun setMtime(path: String, mtime: Long) = Unit

    override fun rename(from: String, to: String): Unit = translatingErrors {
        if (parent(from) != parent(to)) {
            throw LocalFsException.Other("Cannot move files between folders")
        }
        val doc = require(from)
        if (find(to) != null) throw LocalFsException.AlreadyExists()
        val renamed = rename(doc, name(to))
        forget(from)
        ids[to] = renamed.id
    }

    override fun nativePath(path: String): String? = null

    // --- Documents ---

    private fun find(path: String): Doc? {
        if (path.isEmpty()) return query(rootId)
        val name = name(path)
        ids[path]?.let { id ->
            query(id)?.takeIf { it.name == name }?.let { return it }
            forget(path)
        }
        val folder = find(parent(path))?.takeIf { it.isFolder } ?: return null
        val doc = if (tree.authority == EXTERNAL_STORAGE) {
            // These ids are paths, which saves listing a large folder for every new file.
            query(folder.id.trimEnd('/').let { if (it.endsWith(":")) it + name else "$it/$name" })
        } else {
            children(folder.id).find { it.name == name }
        }
        return doc?.also { ids[path] = it.id }
    }

    private fun require(path: String): Doc = find(path) ?: throw LocalFsException.NotFound()

    private fun uri(id: String): Uri = DocumentsContract.buildDocumentUriUsingTree(tree, id)

    /** The document, or null if it does not exist. */
    private fun query(id: String): Doc? = try {
        resolver.query(uri(id), COLUMNS, null, null, null)?.use { if (it.moveToFirst()) it.doc() else null }
    } catch (_: FileNotFoundException) {
        null
    } catch (e: IllegalArgumentException) {
        // How some storage apps report a missing document.
        if (e.cause is FileNotFoundException || e.message.orEmpty().contains("FileNotFound")) null else throw e
    }

    /** Everything in the folder. Fails rather than leaving something out. */
    private fun children(folderId: String): List<Doc> {
        val uri = DocumentsContract.buildChildDocumentsUriUsingTree(tree, folderId)
        val cursor = resolver.query(uri, COLUMNS, null, null, null)
            ?: throw LocalFsException.Other("The folder could not be read")
        return cursor.use {
            it.extras?.getString(DocumentsContract.EXTRA_ERROR)?.let { message ->
                throw LocalFsException.Other(message)
            }
            if (it.extras?.getBoolean(DocumentsContract.EXTRA_LOADING) == true) {
                throw LocalFsException.Other("The folder is still loading")
            }
            buildList { while (it.moveToNext()) add(it.doc()) }
        }
    }

    private fun Cursor.doc() = Doc(
        id = getString(0),
        name = getString(1).orEmpty(),
        mimeType = getString(2).orEmpty(),
        size = if (isNull(3)) 0 else getLong(3),
        modified = if (isNull(4)) null else getLong(4).takeIf { it > 0 },
        flags = getInt(5),
    )

    private fun open(id: String, mode: String): ParcelFileDescriptor =
        resolver.openFileDescriptor(uri(id), mode) ?: throw LocalFsException.NotFound()

    private fun delete(doc: Doc) {
        if (!DocumentsContract.deleteDocument(resolver, uri(doc.id))) {
            throw LocalFsException.Other("\"${doc.name}\" could not be deleted")
        }
    }

    /** Creates a document with exactly this name; Android would otherwise pick a similar one. */
    private fun create(folderId: String, mimeType: String, name: String): Doc {
        val created = DocumentsContract.createDocument(resolver, uri(folderId), mimeType, name)
            ?.let { query(DocumentsContract.getDocumentId(it)) }
            ?: throw LocalFsException.Other("\"$name\" could not be created")
        if (created.name != name) {
            delete(created)
            throw nameNotPossible(name)
        }
        return created
    }

    /** Renames the document to exactly this name, or leaves it as it is. */
    private fun rename(doc: Doc, name: String): Doc {
        val renamed = DocumentsContract.renameDocument(resolver, uri(doc.id), name)
            ?.let { query(DocumentsContract.getDocumentId(it)) }
            ?: throw LocalFsException.Other("\"${doc.name}\" could not be renamed")
        if (renamed.name != name) {
            DocumentsContract.renameDocument(resolver, uri(renamed.id), doc.name)
            throw nameNotPossible(name)
        }
        return renamed
    }

    private fun nameNotPossible(name: String) =
        LocalFsException.Other("This device cannot store a file called \"$name\" here")

    private fun forget(path: String) {
        ids.keys.removeIf { it == path || it.startsWith("$path/") }
    }

    // --- Replacing files ---

    /**
     * Renaming never replaces a file here, so an existing one is first set aside. If the app
     * is killed right then, this puts it back: a file that seems to be gone would otherwise be
     * deleted from the server.
     */
    private fun restoreReplaced(children: List<Doc>) {
        for (old in children.filter { it.name.startsWith(REPLACED_PREFIX) }) {
            val name = old.name.removePrefix(REPLACED_PREFIX)
            if (children.any { it.name == name }) delete(old) else rename(old, name)
        }
    }

    private inner class Writer(
        private val path: String,
        private val folderId: String,
        private var temp: Doc,
    ) : LocalFileWriter {
        private val file = try {
            open(temp.id, "w")
        } catch (e: Exception) {
            attempt { delete(temp) }
            throw e
        }
        private val output = FileOutputStream(file.fileDescriptor)

        override fun write(data: ByteArray) = translatingErrors { output.write(data) }

        /** Leaves out [mtime]; see [setMtime]. */
        override fun commit(mtime: Long?): Unit = translatingErrors {
            output.fd.sync()
            file.close()

            synchronized(replacing) {
                val name = name(path)
                val existing = find(path)
                if (existing?.isFolder == true) throw LocalFsException.AlreadyExists()
                val old = existing?.let { rename(it, REPLACED_PREFIX + name) }
                forget(path)
                try {
                    temp = rename(temp, name)
                } catch (e: Exception) {
                    old?.let { rename(it, name) }
                    throw e
                }
                ids[path] = temp.id
                // The new file is in place; if this fails, the next listing tries again.
                old?.let { attempt { delete(it) } }
            }
        }

        override fun abort(): Unit = translatingErrors {
            attempt { file.close() }
            delete(temp)
        }
    }

    private class Reader(private val input: FileInputStream) : LocalFileReader {
        override fun read(maxBytes: UInt): ByteArray = translatingErrors {
            val buffer = ByteArray(maxBytes.toInt())
            val count = input.read(buffer).coerceAtLeast(0)
            if (count == buffer.size) buffer else buffer.copyOf(count)
        }

        override fun closeFile() = translatingErrors { input.close() }
    }

    private companion object {
        const val EXTERNAL_STORAGE = "com.android.externalstorage.documents"

        /** Android adds no extension to files of this type. */
        const val FILE_TYPE = "application/octet-stream"

        /** Unfinished files, which are not listed. */
        const val TEMP_PREFIX = ".nut-tmp-"
        const val REPLACED_PREFIX = ".nut-tmp-replaced-"

        val COLUMNS = arrayOf(
            Document.COLUMN_DOCUMENT_ID,
            Document.COLUMN_DISPLAY_NAME,
            Document.COLUMN_MIME_TYPE,
            Document.COLUMN_SIZE,
            Document.COLUMN_LAST_MODIFIED,
            Document.COLUMN_FLAGS,
        )

        /** Held while a file is set aside, so that nobody takes it for a leftover. */
        val replacing = Any()

        fun name(path: String) = path.substringAfterLast('/')

        fun parent(path: String) = path.substringBeforeLast('/', "")

        fun join(dir: String, name: String) = if (dir.isEmpty()) name else "$dir/$name"

        /** For steps whose failure changes nothing for the caller. */
        fun attempt(action: () -> Unit) {
            try {
                action()
            } catch (_: Exception) {
            }
        }

        fun <T> translatingErrors(action: () -> T): T = try {
            action()
        } catch (e: LocalFsException) {
            throw e
        } catch (_: FileNotFoundException) {
            throw LocalFsException.NotFound()
        } catch (_: SecurityException) {
            throw LocalFsException.PermissionDenied()
        } catch (e: Exception) {
            throw LocalFsException.Other(e.message ?: e.javaClass.simpleName)
        }
    }
}
