package app.lunta.foryou

import android.content.Intent
import android.net.Uri
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.items
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.OpenInNew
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
import uniffi.lunta_core.FeedPreview
import uniffi.lunta_core.SiteFeedsView
import uniffi.lunta_core.SiteItemView

/**
 * "From the sites you follow" in New for You: the latest posts of news sites and blogs you follow,
 * read straight from each site's RSS or Atom feed (the core's SiteFeeds).
 */
fun LazyListScope.siteFeeds(model: AppModel, showAll: Boolean, onShowAll: () -> Unit, onSettings: () -> Unit) {
    val fy = model.forYou
    val v = fy.sites ?: return
    item { SitesHeader(fy, v) }
    if (!v.on) {
        item {
            Card(Modifier.fillMaxWidth().padding(vertical = 6.dp)) {
                Column(Modifier.padding(16.dp)) {
                    Text("The latest posts of news sites and blogs you choose, straight from each site’s feed.",
                        style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
                    Spacer(Modifier.height(8.dp))
                    Button(onSettings) { Icon(Icons.Filled.RssFeed, null); Spacer(Modifier.width(6.dp)); Text("Follow a Site…") }
                }
            }
        }
        return
    }
    v.problem?.let { p ->
        item {
            Card(Modifier.fillMaxWidth().padding(vertical = 6.dp), colors = CardDefaults.cardColors(containerColor = MaterialTheme.colorScheme.errorContainer)) {
                Column(Modifier.padding(16.dp)) {
                    Text("Couldn’t get the sites’ posts", style = MaterialTheme.typography.titleSmall, color = MaterialTheme.colorScheme.onErrorContainer)
                    Text(p, style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onErrorContainer)
                    TextButton({ fy.runSites() }) { Icon(Icons.Filled.Refresh, null, Modifier.size(18.dp)); Spacer(Modifier.width(6.dp)); Text("Retry") }
                }
            }
        }
    }
    if (v.items.isEmpty() && v.problem == null) {
        item {
            Text(if (fy.sitesRunning || v.lastRun == null) "Looking for the latest posts…" else "No new posts in the last week.",
                Modifier.padding(8.dp), style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
        }
    }
    items(if (showAll) v.items else v.items.take(10), key = { "sf" + it.key }) { p -> SiteItemCard(model, p) }
    if (v.items.size > 10) {
        item { TextButton(onShowAll) { Text(if (showAll) "Fewer" else "All ${v.items.size} posts") } }
    }
}

@Composable
private fun SitesHeader(fy: ForYouModel, v: SiteFeedsView) {
    Row(Modifier.fillMaxWidth().padding(start = 8.dp, top = 18.dp, bottom = 4.dp), verticalAlignment = Alignment.CenterVertically) {
        Column(Modifier.weight(1f)) {
            Text("From the sites you follow", style = MaterialTheme.typography.titleSmall, color = MaterialTheme.colorScheme.primary)
            if (v.subtitle.isNotEmpty()) Text(v.subtitle, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
        }
        if (fy.sitesRunning) CircularProgressIndicator(Modifier.size(18.dp), strokeWidth = 2.dp)
        else if (v.on) IconButton({ fy.runSites() }) { Icon(Icons.Filled.Refresh, "Look for the latest posts now") }
    }
}

private fun openLink(ctx: android.content.Context, link: String) {
    if (link.isNotEmpty()) runCatching { ctx.startActivity(Intent(Intent.ACTION_VIEW, Uri.parse(link))) }
}

/** One post: title, author · site, when it was published, its first lines; Add / Open / Not for Me. */
@Composable
private fun SiteItemCard(model: AppModel, p: SiteItemView) {
    val fy = model.forYou
    val ctx = LocalContext.current
    Card(Modifier.fillMaxWidth().padding(vertical = 6.dp).clickable { openLink(ctx, p.link) }) {
        Column(Modifier.padding(14.dp)) {
            Text(p.title, style = MaterialTheme.typography.titleMedium, maxLines = 3, overflow = TextOverflow.Ellipsis)
            if (p.byline.isNotBlank()) Text(p.byline, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant, maxLines = 1, overflow = TextOverflow.Ellipsis)
            p.published?.let { Text(it, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant) }
            if (p.summary.isNotBlank()) {
                Spacer(Modifier.height(6.dp))
                Text(p.summary, style = MaterialTheme.typography.bodyMedium, maxLines = 4, overflow = TextOverflow.Ellipsis)
            }
            Row(verticalAlignment = Alignment.CenterVertically) {
                val id = p.inLibrary
                if (id != null) {
                    TextButton({ model.scope.launch { model.reload(); model.push(Screen.Info(id)) } }) { Icon(Icons.Filled.Check, null, Modifier.size(18.dp)); Spacer(Modifier.width(4.dp)); Text("In your library") }
                } else {
                    val busy = "sf:" + p.key in fy.adding
                    FilledTonalButton({ fy.addSite(p) }, enabled = !busy) { Icon(Icons.Filled.Add, null, Modifier.size(16.dp)); Spacer(Modifier.width(4.dp)); Text(if (busy) "Adding…" else "Add") }
                }
                Spacer(Modifier.weight(1f))
                if (p.link.isNotEmpty()) IconButton({ openLink(ctx, p.link) }) { Icon(Icons.AutoMirrored.Filled.OpenInNew, "Open in Browser", tint = MaterialTheme.colorScheme.onSurfaceVariant) }
                IconButton({ fy.dismissSite(p.key) }) { Icon(Icons.Outlined.ThumbDown, "Not for Me", tint = MaterialTheme.colorScheme.onSurfaceVariant) }
            }
        }
    }
}

/** The settings: a site's address to find its feed and follow it, and the sites you follow. */
@Composable
fun SiteFeedsSettings(fy: ForYouModel) {
    val scope = rememberCoroutineScope()
    var address by remember { mutableStateOf("") }
    var looking by remember { mutableStateOf(false) }
    var following by remember { mutableStateOf(false) }
    var found by remember { mutableStateOf<FeedPreview?>(null) }
    var problem by remember { mutableStateOf<String?>(null) }
    Spacer(Modifier.height(16.dp))
    Text("Sites you follow", style = MaterialTheme.typography.titleMedium)
    for (s in fy.sites?.sites.orEmpty()) {
        Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
            Column(Modifier.weight(1f)) {
                Text(s.title.ifBlank { s.host })
                Text(s.host, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
            }
            TextButton({ fy.unfollowSite(s.id) }) { Text("Unfollow") }
        }
    }
    Row(verticalAlignment = Alignment.CenterVertically) {
        OutlinedTextField(address, { address = it; found = null; problem = null }, Modifier.weight(1f), singleLine = true, placeholder = { Text("A site’s or a feed’s address") })
        TextButton({
            looking = true; problem = null; found = null
            scope.launch {
                fy.findSite(address).onSuccess { found = it }.onFailure { problem = it.message ?: it.toString() }
                looking = false
            }
        }, enabled = !looking && !following && address.isNotBlank()) { Text(if (looking) "Looking…" else "Find") }
    }
    found?.let { f ->
        Card(Modifier.fillMaxWidth().padding(vertical = 6.dp)) {
            Column(Modifier.padding(14.dp)) {
                Text(f.title.ifBlank { hostOf(f.siteUrl.ifBlank { f.feedUrl }) }, style = MaterialTheme.typography.titleSmall)
                Text(hostOf(f.siteUrl.ifBlank { f.feedUrl }), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                if (f.latest.isNotBlank()) {
                    Spacer(Modifier.height(4.dp))
                    Text("Latest: " + f.latest + if (f.latestDate.isNotBlank()) " · ${f.latestDate}" else "",
                        style = MaterialTheme.typography.bodySmall, maxLines = 2, overflow = TextOverflow.Ellipsis)
                }
                if (f.followed) {
                    Text("Already following.", Modifier.padding(top = 6.dp), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                } else {
                    Button({
                        following = true; problem = null
                        scope.launch {
                            problem = fy.followSite(f.feedUrl.ifBlank { address })
                            following = false
                            if (problem == null) { found = null; address = "" }
                        }
                    }, Modifier.padding(top = 6.dp), enabled = !following) { Icon(Icons.Filled.RssFeed, null, Modifier.size(18.dp)); Spacer(Modifier.width(6.dp)); Text(if (following) "Following…" else "Follow") }
                }
            }
        }
    }
    problem?.let { Text(it, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.error) }
    Text("Posts come straight from each site; Lunta asks no other service.",
        Modifier.padding(top = 4.dp), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
}

private fun hostOf(url: String): String = runCatching { Uri.parse(url).host }.getOrNull()?.removePrefix("www.") ?: url
