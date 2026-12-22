package app.lunta.foryou

import android.content.Intent
import android.net.Uri
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.items
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.*
import androidx.compose.material.icons.outlined.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import app.lunta.AppModel
import app.lunta.Screen
import kotlinx.coroutines.launch
import uniffi.lunta_core.FromLibraryPaper
import uniffi.lunta_core.FromLibraryView

private const val SENDS_DOIS = "This sends the DOIs of your papers to OpenAlex."

/**
 * "From your library" in New for You: once a week, papers your library is built on but that aren't
 * in it, old or new (the core's FromYourLibrary: those several of your papers cite, or that cite
 * several of them, from OpenAlex). Off until turned on, as it sends your papers' DOIs.
 */
fun LazyListScope.fromYourLibrary(model: AppModel) {
    val fy = model.forYou
    val v = fy.fromLib ?: return
    item { FromLibraryHeader(fy, v) }
    if (!v.on) {
        item {
            Card(Modifier.fillMaxWidth().padding(vertical = 6.dp)) {
                Column(Modifier.padding(16.dp)) {
                    Text("Papers your library is built on but that you don't have yet, old or new: the ones several of your papers cite, or that cite several of them. Updated once a week.",
                        style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
                    Spacer(Modifier.height(4.dp))
                    Text(SENDS_DOIS, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                    Spacer(Modifier.height(8.dp))
                    Button({ fy.setFromLibraryOn(true) }, enabled = !fy.fromLibRunning) { Icon(Icons.Outlined.AccountTree, null); Spacer(Modifier.width(6.dp)); Text("Show From Your Library") }
                }
            }
        }
        return
    }
    v.problem?.let { p ->
        item {
            Card(Modifier.fillMaxWidth().padding(vertical = 6.dp), colors = CardDefaults.cardColors(containerColor = MaterialTheme.colorScheme.errorContainer)) {
                Column(Modifier.padding(16.dp)) {
                    Text("Couldn’t get papers from your library", style = MaterialTheme.typography.titleSmall, color = MaterialTheme.colorScheme.onErrorContainer)
                    Text(p, style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onErrorContainer)
                    TextButton({ fy.runFromLibrary() }) { Icon(Icons.Filled.Refresh, null, Modifier.size(18.dp)); Spacer(Modifier.width(6.dp)); Text("Retry") }
                }
            }
        }
    }
    if (v.papers.isEmpty() && v.problem == null) {
        item {
            Text(if (fy.fromLibRunning || v.lastRun == null) "Looking through your library…" else "No new suggestions this week.",
                Modifier.padding(8.dp), style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
        }
    }
    items(v.papers, key = { "fl" + it.key }) { p -> FromLibraryCard(model, p) }
}

@Composable
private fun FromLibraryHeader(fy: ForYouModel, v: FromLibraryView) {
    Row(Modifier.fillMaxWidth().padding(start = 8.dp, top = 18.dp, bottom = 4.dp), verticalAlignment = Alignment.CenterVertically) {
        Column(Modifier.weight(1f)) {
            Text("From your library", style = MaterialTheme.typography.titleSmall, color = MaterialTheme.colorScheme.primary)
            if (v.subtitle.isNotEmpty()) Text(v.subtitle, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
        }
        if (fy.fromLibRunning) CircularProgressIndicator(Modifier.size(18.dp), strokeWidth = 2.dp)
        else if (v.on) IconButton({ fy.runFromLibrary() }) { Icon(Icons.Filled.Refresh, "Look through your library now") }
    }
}

/** One paper: title, byline, why it is here, a line from the abstract, Add (or Open) / Not for Me. Tapping it opens its link. */
@Composable
private fun FromLibraryCard(model: AppModel, p: FromLibraryPaper) {
    val fy = model.forYou
    val ctx = LocalContext.current
    val open = Modifier.clickable(enabled = p.link.isNotEmpty()) { runCatching { ctx.startActivity(Intent(Intent.ACTION_VIEW, Uri.parse(p.link))) } }
    Card(Modifier.fillMaxWidth().padding(vertical = 6.dp).then(open)) {
        Column(Modifier.padding(14.dp)) {
            Text(p.title, style = MaterialTheme.typography.titleMedium, maxLines = 3, overflow = TextOverflow.Ellipsis)
            if (p.byline.isNotBlank()) Text(p.byline, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant, maxLines = 1, overflow = TextOverflow.Ellipsis)
            if (p.reason.isNotBlank()) {
                Spacer(Modifier.height(4.dp))
                Text(p.reason, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant, maxLines = 2, overflow = TextOverflow.Ellipsis)
            }
            if (p.line.isNotBlank()) {
                Spacer(Modifier.height(6.dp))
                Text(p.line, style = MaterialTheme.typography.bodyMedium, maxLines = 4, overflow = TextOverflow.Ellipsis)
            }
            Row(verticalAlignment = Alignment.CenterVertically) {
                val id = p.inLibrary
                if (id != null) {
                    TextButton({ model.scope.launch { model.reload(); model.push(Screen.Info(id)) } }) { Icon(Icons.Filled.Check, null, Modifier.size(18.dp)); Spacer(Modifier.width(4.dp)); Text("Open") }
                } else {
                    val busy = "fl:" + p.key in fy.adding
                    FilledTonalButton({ fy.addFromLibrary(p) }, enabled = !busy) { Icon(Icons.Filled.Add, null, Modifier.size(16.dp)); Spacer(Modifier.width(4.dp)); Text(if (busy) "Adding…" else "Add") }
                }
                Spacer(Modifier.weight(1f))
                IconButton({ fy.dismissFromLibrary(p.key) }) { Icon(Icons.Outlined.ThumbDown, "Not for Me", tint = MaterialTheme.colorScheme.onSurfaceVariant) }
            }
        }
    }
}

/** The setting: on or off. */
@Composable
fun FromLibrarySettings(fy: ForYouModel) {
    val on = fy.fromLib?.on == true
    Spacer(Modifier.height(16.dp))
    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
        Text("Show From your library", Modifier.weight(1f), style = MaterialTheme.typography.titleMedium)
        Switch(on, { fy.setFromLibraryOn(it) })
    }
    Text("Once a week, papers several of your papers cite, or that cite several of them, that aren’t in your library. $SENDS_DOIS",
        Modifier.padding(top = 4.dp), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
}
