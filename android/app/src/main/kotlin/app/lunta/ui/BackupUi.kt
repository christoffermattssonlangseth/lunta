package app.lunta.ui

import android.icu.text.ListFormatter
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import app.lunta.LibraryBackup
import uniffi.lunta_core.LibrarySnapshot
import uniffi.lunta_core.RestorePreview
import uniffi.lunta_core.RestoreReason
import java.text.DateFormat
import java.util.Date

private fun date(s: LibrarySnapshot): String =
    DateFormat.getDateTimeInstance(DateFormat.MEDIUM, DateFormat.SHORT).format(Date(s.created))

private fun count(n: Int, noun: String) = if (n == 1) "1 $noun" else "$n ${noun}s"
private fun highlights(n: UInt) = if (n == 1u) "1 highlight or note" else "$n highlights and notes"

private fun summary(p: RestorePreview): String {
    val parts = buildList {
        if (p.papers.isNotEmpty()) add(count(p.papers.size, "paper"))
        if (p.highlights > 0u) add(highlights(p.highlights))
        if (p.folders.isNotEmpty()) add(count(p.folders.size, "folder"))
        if (p.tags.isNotEmpty()) add(count(p.tags.size, "tag"))
        if (p.files > 0u) add(count(p.files.toInt(), "file"))
    }
    return if (parts.isEmpty()) "" else ListFormatter.getInstance().format(parts)
}

private fun exportedText(exported: LibraryBackup.Exported): String {
    val r = exported.report
    var text = "Exported ${count(r.papers.toInt(), "paper")} to “${exported.name}”."
    if (r.notHere.isNotEmpty()) {
        val n = if (r.notHere.size == 1) "1 file is" else "${r.notHere.size} files are"
        text += " $n only in Google Drive and not in it: turn on “Keep all papers on this phone” in Settings and sync first to include them."
    }
    if (r.failed.isNotEmpty()) text += " ${r.failed.size} couldn’t be written."
    return text
}

@Composable
private fun Hint(text: String) {
    Text(text, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
}

@Composable
fun BackupSetting(backup: LibraryBackup, onDismiss: () -> Unit) {
    Text("Back up", style = MaterialTheme.typography.titleMedium)
    Hint(backup.snapshots.firstOrNull()?.let { "Last snapshot ${date(it)}" } ?: "No snapshot yet")
    OutlinedButton({ onDismiss(); backup.open = true }, Modifier.padding(top = 8.dp)) { Text("Back Up & Restore…") }
}

@Composable
fun BackupDialog(backup: LibraryBackup) {
    if (!backup.open) return
    val export = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocumentTree()) { it?.let(backup::export) }
    val restore = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocumentTree()) { it?.let(backup::compareFolder) }
    LaunchedEffect(backup) { backup.reloadList() }
    var all by remember { mutableStateOf(false) }
    val idle = backup.working == null
    val pending = backup.pending
    Dialog({
        if (pending != null) backup.dismissPreview() else if (idle) backup.open = false
    }, DialogProperties(usePlatformDefaultWidth = false)) {
        Surface(Modifier.fillMaxSize().padding(12.dp), shape = MaterialTheme.shapes.large) {
            Column(Modifier.padding(16.dp)) {
                if (pending != null) {
                    RestoreConfirmation(backup, pending)
                    return@Column
                }
                Text("Back Up & Restore", style = MaterialTheme.typography.titleLarge)
                LazyColumn(Modifier.weight(1f).fillMaxWidth().padding(vertical = 8.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    backup.lastRestore?.let { done ->
                        item {
                            val what = summary(done.report.preview)
                            if (what.isEmpty()) {
                                Text("Nothing to restore from ${done.name}: your library has everything it has.")
                            } else {
                                Text("Restored $what from ${done.name}.")
                                TextButton(backup::undoRestore, enabled = idle) { Text("Undo Restore") }
                                Hint("Undo moves the papers it brought back to Recently Deleted and takes out the highlights, folders and tags it added.")
                            }
                        }
                    }
                    item { Text("Daily Snapshots", style = MaterialTheme.typography.titleMedium) }
                    if (backup.snapshots.isEmpty()) item {
                        Hint("No snapshot yet: the first is made a minute after the library opens.")
                    }
                    items(if (all) backup.snapshots else backup.snapshots.take(5), key = { it.id }) { s ->
                        val whenMade = date(s)
                        Row(verticalAlignment = Alignment.CenterVertically) {
                            Column(Modifier.weight(1f)) {
                                Text(whenMade)
                                Hint("${count(s.papers.toInt(), "paper")}, ${highlights(s.highlights)}")
                            }
                            TextButton({ backup.compare(s, "the snapshot of $whenMade") }, enabled = idle) { Text("Restore…") }
                        }
                    }
                    if (backup.snapshots.size > 5) item {
                        TextButton({ all = !all }) { Text(if (all) "Show Fewer" else "Show All ${backup.snapshots.size}") }
                    }
                    item {
                        OutlinedButton(backup::snapshotNow, enabled = idle) { Text("Make Snapshot Now") }
                        Hint("Once a day Lunta keeps a copy of your library’s changes on this device only: papers, details, tags, folders, highlights, notes and drawings (not the PDFs). The last 14 days are kept. Restore brings back what was deleted or damaged since, without changing anything else.")
                    }
                    item {
                        HorizontalDivider(Modifier.padding(vertical = 8.dp))
                        Text("Export", style = MaterialTheme.typography.titleMedium)
                        OutlinedButton({ export.launch(null) }, enabled = idle) { Text("Export Library…") }
                        backup.exported?.let { Text(exportedText(it), style = MaterialTheme.typography.bodyMedium) }
                        Hint("A folder with your PDFs in their folders, library.bib and library.ris, a Markdown file of highlights and notes for each paper, and a complete copy of the library, to keep somewhere safe or bring back with Restore from a Folder….")
                    }
                    item {
                        OutlinedButton({ restore.launch(null) }, enabled = idle) { Text("Restore from a Folder…") }
                        Hint("A folder made by Export Library…, or a Lunta library folder: what your library no longer has comes back, as from a snapshot.")
                    }
                }
                val progress = backup.exporting
                if (progress != null) {
                    LinearProgressIndicator({ progress.fraction }, Modifier.fillMaxWidth())
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        Text(progress.step, Modifier.weight(1f), style = MaterialTheme.typography.bodySmall)
                        TextButton(backup::cancelExport) { Text("Cancel") }
                    }
                } else {
                    backup.working?.let {
                        LinearProgressIndicator(Modifier.fillMaxWidth())
                        Hint(it)
                    }
                    backup.problem?.let { Text(it, color = MaterialTheme.colorScheme.error, style = MaterialTheme.typography.bodySmall) }
                    TextButton({ backup.open = false }, Modifier.align(Alignment.End), enabled = idle) { Text("Done") }
                }
            }
        }
    }
}

@Composable
private fun ColumnScope.RestoreConfirmation(backup: LibraryBackup, pending: LibraryBackup.Pending) {
    val p = pending.preview
    val what = summary(p)
    Text("Restore", style = MaterialTheme.typography.titleLarge)
    LazyColumn(Modifier.weight(1f).fillMaxWidth().padding(vertical = 12.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
        if (what.isEmpty()) {
            item { Text("Your library has everything ${pending.name} has: there is nothing to restore.") }
        } else {
            item { Text("Restore brings back $what that your library no longer has. Nothing in your library is changed or removed: newer edits stay as they are.") }
            if (p.papers.isNotEmpty()) item { Text("Papers", style = MaterialTheme.typography.titleMedium) }
            items(p.papers) { info ->
                val reason = when (info.reason) {
                    RestoreReason.DELETED_FOR_GOOD -> "Deleted for good: comes back as a restored copy"
                    RestoreReason.RECENTLY_DELETED -> "In Recently Deleted: put back"
                    RestoreReason.MISSING -> "Missing from the library’s change logs: added again"
                }
                Text(info.title.ifEmpty { "Untitled" }, maxLines = 2, overflow = TextOverflow.Ellipsis)
                Hint(reason + if (info.highlights == 0u) "" else ", with ${highlights(info.highlights)}")
            }
            if (p.folders.isNotEmpty() || p.tags.isNotEmpty()) item {
                Text("Folders and Tags", style = MaterialTheme.typography.titleMedium)
                if (p.folders.isNotEmpty()) Text("Folders: ${p.folders.joinToString()}")
                if (p.tags.isNotEmpty()) Text("Tags: ${p.tags.joinToString()}")
            }
            item { Hint("A paper deleted for good comes back as a restored copy, with its highlights, notes, tags and folders; its PDF is in the copy only if it is in the snapshot or export (snapshots keep no PDFs: Find PDF gets it again). You can undo the restore afterwards.") }
        }
    }
    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.End) {
        TextButton(backup::dismissPreview) { Text(if (what.isEmpty()) "OK" else "Cancel") }
        if (what.isNotEmpty()) Button(backup::restore) { Text("Restore") }
    }
}
