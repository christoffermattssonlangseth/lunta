package app.lunta

import android.content.ContentResolver
import android.net.Uri
import android.provider.DocumentsContract
import android.provider.DocumentsContract.Document
import android.webkit.MimeTypeMap
import java.io.File
import java.io.IOException
import java.util.concurrent.atomic.AtomicBoolean

/**
 * The Files picker grants a document tree, while the core reads and writes paths. Restore stages
 * just the library files the core compares, once for both preview and restore. Export streams the
 * completed local export to a new folder in the tree. Never merge with an earlier export.
 */
internal class BackupFolder(private val resolver: ContentResolver, private val tree: Uri) {
    private val root = DocumentsContract.buildDocumentUriUsingTree(tree, DocumentsContract.getTreeDocumentId(tree))

    private data class Entry(val uri: Uri, val name: String, val directory: Boolean)

    private fun name(uri: Uri): String {
        resolver.query(uri, arrayOf(Document.COLUMN_DISPLAY_NAME), null, null, null)?.use {
            if (it.moveToFirst()) return it.getString(0)
        }
        throw IOException("Couldn’t read the file name.")
    }

    private fun children(folder: Uri): List<Entry> {
        val uri = DocumentsContract.buildChildDocumentsUriUsingTree(tree, DocumentsContract.getDocumentId(folder))
        val columns = arrayOf(Document.COLUMN_DOCUMENT_ID, Document.COLUMN_DISPLAY_NAME, Document.COLUMN_MIME_TYPE)
        return resolver.query(uri, columns, null, null, null)?.use { c ->
            val entries = mutableListOf<Entry>()
            while (c.moveToNext()) {
                val child = DocumentsContract.buildDocumentUriUsingTree(tree, c.getString(0))
                entries += Entry(child, c.getString(1), c.getString(2) == Document.MIME_TYPE_DIR)
            }
            if (c.extras.getBoolean(DocumentsContract.EXTRA_LOADING)) throw IOException("The folder is still loading. Try again in a moment.")
            c.extras.getString(DocumentsContract.EXTRA_ERROR)?.let { throw IOException(it) }
            entries
        } ?: throw IOException("Couldn’t read the folder.")
    }

    fun readLibrary(into: File): String {
        val top = children(root)
        val library = top.firstOrNull { it.directory && it.name == "Library" }
        val files = if (library != null && top.none { it.directory && it.name == "ops" }) children(library.uri) else top

        // Names come from a document provider. Accept only plain components, and reject
        // duplicates rather than overwriting a log or silently renaming a paper's files.
        fun target(parent: File, child: Entry): File {
            val n = child.name
            require(n.isNotEmpty() && !n.startsWith('.') && n.none { it == '/' || it == '\\' || it == '\u0000' })
            return File(parent, n)
        }
        fun copy(parent: File, child: Entry) {
            val out = target(parent, child)
            if (!out.createNewFile()) throw IOException("More than one file named “${child.name}”.")
            resolver.openInputStream(child.uri)?.use { input -> out.outputStream().use { input.copyTo(it) } }
                ?: throw IOException("Couldn’t read “${child.name}”.")
        }

        for (entry in files) {
            if (entry.name.startsWith('.')) continue
            when {
                !entry.directory && entry.name.endsWith(".json") -> copy(into, entry)
                entry.directory && entry.name == "ops" -> {
                    val ops = target(into, entry)
                    if (!ops.mkdir()) throw IOException("Couldn’t copy the change logs.")
                    for (log in children(entry.uri)) {
                        if (!log.directory && !log.name.startsWith('.') && log.name.endsWith(".jsonl")) copy(ops, log)
                    }
                }
                entry.directory && entry.name == "papers" -> {
                    val papers = target(into, entry)
                    if (!papers.mkdir()) throw IOException("Couldn’t copy the papers.")
                    for (paper in children(entry.uri)) {
                        if (!paper.directory || paper.name.startsWith('.')) continue
                        val dir = target(papers, paper)
                        if (!dir.mkdir()) throw IOException("Couldn’t copy “${paper.name}”.")
                        for (file in children(paper.uri)) if (!file.directory && !file.name.startsWith('.')) copy(dir, file)
                    }
                }
            }
        }
        return name(root)
    }

    private fun create(parent: Uri, type: String, name: String): Uri =
        DocumentsContract.createDocument(resolver, parent, type, name) ?: throw IOException("Couldn’t create “$name”.")

    /** Returns the actual folder name, or null if cancelled. Check even within a large PDF. */
    fun writeExport(from: File, stop: AtomicBoolean, progress: (Float) -> Unit): String? {
        val taken = children(root).map { it.name.lowercase() }.toSet()
        var folder = from.name
        var n = 2
        while (folder.lowercase() in taken) folder = "${from.name} ${n++}"
        val total = from.walkTopDown().count { it.isFile }.coerceAtLeast(1)
        var done = 0
        val buffer = ByteArray(128 * 1024)
        fun write(dir: File, parent: Uri) {
            for (file in dir.listFiles() ?: throw IOException("Couldn’t read “${dir.name}”.")) {
                if (stop.get()) return
                val type = if (file.isDirectory) Document.MIME_TYPE_DIR else
                    MimeTypeMap.getSingleton().getMimeTypeFromExtension(file.extension.lowercase()) ?: "application/octet-stream"
                var dest = create(parent, type, file.name)
                // Some providers append an extension for an unknown MIME type. Keep the exact
                // names the core uses, in particular ops/*.jsonl and the paper files.
                if (name(dest) != file.name) {
                    dest = DocumentsContract.renameDocument(resolver, dest, file.name) ?: dest
                    if (name(dest) != file.name) throw IOException("This folder can’t keep the name “${file.name}”.")
                }
                if (file.isDirectory) {
                    write(file, dest)
                } else {
                    val stream = resolver.openOutputStream(dest) ?: throw IOException("Couldn’t write “${file.name}”.")
                    stream.use { out ->
                        file.inputStream().use { input ->
                            while (!stop.get()) {
                                val size = input.read(buffer)
                                if (size < 0) break
                                out.write(buffer, 0, size)
                            }
                        }
                    }
                    done++
                    if (done % 10 == 0 || done == total) progress(done.toFloat() / total)
                }
            }
        }

        if (stop.get()) return null
        val dest = create(root, Document.MIME_TYPE_DIR, folder)
        var complete = false
        try {
            val actual = name(dest)
            write(from, dest)
            if (stop.get()) return null
            complete = true
            return actual
        } finally {
            if (!complete && !DocumentsContract.deleteDocument(resolver, dest)) {
                throw IOException("Couldn’t remove the incomplete export “$folder”.")
            }
        }
    }
}
