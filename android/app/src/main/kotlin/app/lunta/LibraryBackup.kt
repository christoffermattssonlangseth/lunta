package app.lunta

import android.net.Uri
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.async
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import uniffi.lunta_core.*
import java.io.File
import java.nio.file.Files
import java.util.concurrent.atomic.AtomicBoolean

/** Back Up & Restore. The timer, pending comparison and last Undo belong to the open library. */
class LibraryBackup(private val model: AppModel) {
    data class Pending(val source: File, val name: String, val preview: RestorePreview, val temporary: Boolean)
    data class Restored(val name: String, val report: RestoreReport)
    data class Progress(val fraction: Float, val step: String)
    data class Exported(val name: String, val report: LibraryExportReport)

    var open by mutableStateOf(false)
    var snapshots by mutableStateOf<List<LibrarySnapshot>>(emptyList())
        private set
    var pending by mutableStateOf<Pending?>(null)
        private set
    var lastRestore by mutableStateOf<Restored?>(null)
        private set
    var working by mutableStateOf<String?>(null)
        private set
    var problem by mutableStateOf<String?>(null)
        private set
    var exporting by mutableStateOf<Progress?>(null)
        private set
    var exported by mutableStateOf<Exported?>(null)
        private set

    private val dir = File(model.app.filesDir, "Snapshots").absolutePath
    private val snapshotLock = Mutex()
    private var timer: Job? = null
    private var cancel: AtomicBoolean? = null

    // Keep a picked library intact until the user answers, even under cache pressure. Clear any
    // staging folders left by a process death before creating the first one in this process.
    private val staging = model.scope.async(Dispatchers.IO) {
        File(model.app.noBackupFilesDir, "backup-work").apply { deleteRecursively(); mkdirs() }
    }

    private suspend fun temporaryFolder() = Files.createTempDirectory(staging.await().toPath(), "copy-").toFile()

    fun libraryOpened(lib: Library?) {
        timer?.cancel()
        cancelExport()
        dismissPreview()
        open = false
        lastRestore = null
        exported = null
        problem = null
        if (lib == null) return
        timer = model.scope.launch {
            reloadList()
            delay(45_000)
            while (model.library === lib) {
                withContext(Dispatchers.IO) {
                    snapshotLock.withLock { runCatching { lib.dailySnapshot(dir) } }
                }
                reloadList()
                delay(3_600_000)
            }
        }
    }

    suspend fun reloadList() {
        snapshots = withContext(Dispatchers.IO) { librarySnapshots(dir) }
    }

    private fun run(label: String, prefix: String, action: suspend (Library) -> Unit) {
        val lib = model.library ?: return
        if (working != null || pending != null) return
        working = label
        problem = null
        model.scope.launch {
            try {
                action(lib)
            } catch (e: Exception) {
                problem = prefix + (e.message ?: e.toString())
            } finally {
                working = null
            }
        }
    }

    fun snapshotNow() = run("Making a snapshot…", "Couldn’t make a snapshot: ") { lib ->
        val snapshot = withContext(Dispatchers.IO) { snapshotLock.withLock { lib.makeSnapshot(dir) } }
        if (snapshot.reason == SnapshotReason.UNCHANGED) problem = "Nothing has changed since the last snapshot."
        reloadList()
    }

    fun compare(snapshot: LibrarySnapshot, name: String) = run("Comparing with your library…", "") { lib ->
        val preview = withContext(Dispatchers.IO) { lib.restorePreview(snapshot.path) }
        if (model.library === lib) pending = Pending(File(snapshot.path), name, preview, false)
    }

    fun compareFolder(tree: Uri) = run("Comparing with your library…", "") { lib ->
        val copy = withContext(Dispatchers.IO) { temporaryFolder() }
        try {
            val result = withContext(Dispatchers.IO) {
                val name = BackupFolder(model.app.contentResolver, tree).readLibrary(copy)
                Pending(copy, name, lib.restorePreview(copy.path), true)
            }
            if (model.library === lib) pending = result
        } finally {
            if (pending?.source != copy) withContext(Dispatchers.IO) { copy.deleteRecursively() }
        }
    }

    fun dismissPreview() {
        val p = pending ?: return
        pending = null
        if (p.temporary) model.scope.launch(Dispatchers.IO) { p.source.deleteRecursively() }
    }

    fun restore() {
        val p = pending ?: return
        pending = null
        run("Restoring…", "Couldn’t restore: ") { lib ->
            try {
                val report = withContext(Dispatchers.IO) { lib.restoreFrom(p.source.path) }
                if (model.library === lib) {
                    lastRestore = Restored(p.name, report)
                    if (report.failed.isNotEmpty()) problem = "Some files couldn’t be copied back: " + report.failed.take(3).joinToString()
                }
            } finally {
                if (p.temporary) withContext(Dispatchers.IO) { p.source.deleteRecursively() }
                model.reload()
            }
        }
    }

    fun undoRestore() = run("Undoing the restore…", "Couldn’t undo the restore: ") { lib ->
        val done = lastRestore ?: return@run
        lastRestore = null
        try {
            withContext(Dispatchers.IO) { lib.undoRestore(done.report) }
        } finally {
            model.reload()
        }
    }

    fun cancelExport() { cancel?.set(true) }

    fun export(tree: Uri) = run("Starting…", "Couldn’t export the library: ") { lib ->
        val stop = AtomicBoolean()
        cancel = stop
        exported = null
        exporting = Progress(0f, "Starting…")
        fun update(fraction: Float, step: String) {
            model.scope.launch { if (cancel === stop) exporting = Progress(fraction, step) }
        }
        // The first half is the core's export. The second is the copy through the Files picker.
        val listener = object : ExportListener {
            override fun onProgress(done: ULong, total: ULong, step: String) {
                if (done < total) update(0.5f * done.toFloat() / total.toFloat(), step)
            }
            override fun isCancelled(): Boolean = stop.get()
        }
        try {
            val result = withContext(Dispatchers.IO) {
                val temp = temporaryFolder()
                try {
                    val report = lib.exportLibrary(temp.path, listener)
                    if (report.cancelled || stop.get()) return@withContext null
                    update(0.5f, "Copying the library…")
                    val name = BackupFolder(model.app.contentResolver, tree).writeExport(File(report.folder), stop) {
                        update(0.5f + 0.5f * it, "Copying the library…")
                    }
                    name?.let { Exported(it, report) }
                } finally {
                    temp.deleteRecursively()
                }
            }
            if (model.library === lib) exported = result
        } finally {
            cancel = null
            exporting = null
        }
    }
}
