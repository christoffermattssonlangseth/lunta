package app.lunta.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material.icons.filled.MoreVert
import androidx.compose.material.icons.outlined.Delete
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import app.lunta.*
import uniffi.lunta_core.TrashedPaper

/** "Deleted today", "Deleted 12 days ago", from when the paper was deleted. */
fun deletedWhen(t: TrashedPaper, now: Long = System.currentTimeMillis()): String {
    val zone = java.time.ZoneId.systemDefault()
    val then = java.time.Instant.ofEpochMilli(t.trashedAt).atZone(zone).toLocalDate()
    val days = java.time.temporal.ChronoUnit.DAYS.between(then, java.time.Instant.ofEpochMilli(now).atZone(zone).toLocalDate())
    return when {
        days <= 0L -> "Deleted today"
        days == 1L -> "Deleted yesterday"
        days <= 60L -> "Deleted $days days ago"
        else -> "Deleted " + then.format(java.time.format.DateTimeFormatter.ofLocalizedDate(java.time.format.FormatStyle.MEDIUM))
    }
}

/** What Delete now / Empty asks about: the papers, and whether it is all of Recently Deleted. */
private data class TrashDeletion(val ids: List<String>, val all: Boolean = false)

/**
 * Recently Deleted: deleted papers, the latest first, with their files,
 * highlights and notes kept. Tap papers to pick them; Put back or Delete now in the bar below.
 * The menu empties it. Deleting for good is asked first.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun TrashScreen(model: AppModel) {
    var picked by remember { mutableStateOf(setOf<String>()) }
    var menu by remember { mutableStateOf(false) }
    var deleting by remember { mutableStateOf<TrashDeletion?>(null) }
    val trashed = model.trashed
    // put back or deleted (here or on another device): out of the selection
    LaunchedEffect(trashed) { picked = picked.filter { id -> trashed.any { it.paper.id == id } }.toSet() }

    Scaffold(
        topBar = {
            TopAppBar(
                title = { Text("Recently Deleted", maxLines = 1, overflow = TextOverflow.Ellipsis) },
                navigationIcon = { IconButton({ model.pop() }) { Icon(Icons.AutoMirrored.Filled.ArrowBack, "Back") } },
                actions = {
                    if (trashed.isNotEmpty()) Box {
                        IconButton({ menu = true }) { Icon(Icons.Filled.MoreVert, "More") }
                        DropdownMenu(menu, { menu = false }) {
                            DropdownMenuItem(
                                { Text(if (picked.size == trashed.size) "Deselect all" else "Select all") },
                                { menu = false; picked = if (picked.size == trashed.size) emptySet() else trashed.map { it.paper.id }.toSet() },
                            )
                            DropdownMenuItem(
                                { Text("Empty Recently Deleted…", color = MaterialTheme.colorScheme.error) },
                                { menu = false; deleting = TrashDeletion(trashed.map { it.paper.id }, all = true) },
                            )
                        }
                    }
                },
            )
        },
        bottomBar = {
            if (picked.isNotEmpty()) BottomAppBar {
                val n = picked.size
                TextButton({ val ids = picked.toList(); picked = emptySet(); model.putBack(ids) }) {
                    Text(if (n == 1) "Put back" else "Put back $n")
                }
                Spacer(Modifier.weight(1f))
                Text(if (n == 1) "1 paper" else "$n papers", style = MaterialTheme.typography.labelLarge)
                Spacer(Modifier.weight(1f))
                TextButton({ deleting = TrashDeletion(picked.toList()) }, colors = ButtonDefaults.textButtonColors(contentColor = MaterialTheme.colorScheme.error)) {
                    Text(if (n == 1) "Delete now" else "Delete $n now")
                }
            }
        },
        containerColor = MaterialTheme.colorScheme.background,
    ) { pad ->
        if (trashed.isEmpty()) {
            Box(Modifier.padding(pad).fillMaxSize().padding(32.dp), contentAlignment = Alignment.Center) {
                Text(
                    "No recently deleted papers. Papers you delete stay here, so you can put them back.",
                    color = MaterialTheme.colorScheme.onSurfaceVariant, textAlign = TextAlign.Center,
                )
            }
            return@Scaffold
        }
        LazyColumn(Modifier.padding(pad).fillMaxSize(), contentPadding = PaddingValues(bottom = 24.dp)) {
            items(trashed, key = { it.paper.id }) { t ->
                val id = t.paper.id
                TrashRow(t, id in picked) { picked = if (id in picked) picked - id else picked + id }
                HorizontalDivider(Modifier.padding(start = 56.dp), color = MaterialTheme.colorScheme.outlineVariant)
            }
            item {
                Text(
                    "Deleted papers stay here until you delete them for good.",
                    Modifier.padding(16.dp), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
        }
    }

    deleting?.let { d ->
        val n = d.ids.size
        val one = if (n == 1) trashed.firstOrNull { it.paper.id == d.ids[0] } else null
        AlertDialog(
            onDismissRequest = { deleting = null },
            title = {
                Text(
                    when {
                        d.all -> "Empty Recently Deleted?"
                        one != null -> "Delete “${one.paper.meta.title.ifBlank { "Untitled" }}” permanently?"
                        else -> "Delete $n papers permanently?"
                    },
                )
            },
            text = {
                Text(
                    if (n == 1) "Its PDF, reading view, highlights and notes are removed from all your devices. This can’t be undone."
                    else "Their PDFs, reading views, highlights and notes are removed from all your devices. This can’t be undone.",
                )
            },
            confirmButton = {
                TextButton(
                    { deleting = null; picked = picked - d.ids.toSet(); model.deleteNow(d.ids) },
                    colors = ButtonDefaults.textButtonColors(contentColor = MaterialTheme.colorScheme.error),
                ) { Text(if (n == 1) "Delete" else "Delete $n") }
            },
            dismissButton = { TextButton({ deleting = null }) { Text("Cancel") } },
        )
    }
}

@Composable
private fun TrashRow(t: TrashedPaper, picked: Boolean, onToggle: () -> Unit) {
    val p = t.paper
    Row(
        Modifier.fillMaxWidth().background(MaterialTheme.colorScheme.background)
            .clickable(role = Role.Checkbox, onClick = onToggle).padding(vertical = 10.dp, horizontal = 12.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Checkbox(picked, { onToggle() })
        Spacer(Modifier.width(8.dp))
        Column(Modifier.weight(1f)) {
            Text(p.meta.title.ifBlank { "Untitled" }, style = MaterialTheme.typography.bodyLarge, maxLines = 2, overflow = TextOverflow.Ellipsis)
            val sub = listOf(authorsLine(p), p.meta.date.take(4)).filter { it.isNotBlank() }.joinToString(" · ")
            if (sub.isNotEmpty()) Text(sub, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant, maxLines = 1, overflow = TextOverflow.Ellipsis)
            Text(deletedWhen(t), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.tertiary)
        }
        Icon(Icons.Outlined.Delete, null, Modifier.size(18.dp), tint = MaterialTheme.colorScheme.outline)
    }
}
