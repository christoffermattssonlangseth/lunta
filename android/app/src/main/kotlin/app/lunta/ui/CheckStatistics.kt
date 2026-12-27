package app.lunta.ui

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.CheckCircle
import androidx.compose.material.icons.filled.Error
import androidx.compose.material.icons.filled.Warning
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.unit.dp
import app.lunta.AppModel
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import uniffi.lunta_core.*
import java.util.Locale

/** A verdict as the list says it. */
fun statVerdictName(v: StatVerdict): String = when (v) {
    StatVerdict.CONSISTENT -> "Consistent"
    StatVerdict.CONSISTENT_ONE_TAILED -> "Consistent if one-tailed"
    StatVerdict.INCONSISTENT -> "Inconsistent"
    StatVerdict.DECISION_ERROR -> "Decision error"
}

/** "p = .036", "p < .001" as APA writes them. */
fun statP(p: Double): String = if (p < 0.001) "p < .001" else "p = " + String.format(Locale.ROOT, "%.3f", p).removePrefix("0")

/**
 * Check Statistics (CheckStatistics.swift on the iPhone): the p-values the paper reports,
 * recomputed from their test statistics as statcheck does (core/src/statcheck.rs: t, F, χ², r
 * and z in APA style, two-tailed, rounding allowed). Tapping one finds it in the paper. On the phone.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun CheckStatisticsSheet(model: AppModel, paperId: String, onShow: (String) -> Unit, onDismiss: () -> Unit) {
    var results by remember { mutableStateOf<List<StatResult>?>(null) }
    LaunchedEffect(paperId) {
        val lib = model.library ?: return@LaunchedEffect
        results = withContext(Dispatchers.IO) { lib.checkStatistics(paperId) }
    }
    ModalBottomSheet(onDismiss) {
        Column(Modifier.padding(horizontal = 24.dp).padding(bottom = 24.dp)) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text("Check Statistics", Modifier.weight(1f), style = MaterialTheme.typography.titleLarge)
                TextButton(onDismiss) { Text("Done") }
            }
            val all = results
            when {
                all == null -> CircularProgressIndicator(Modifier.size(20.dp), strokeWidth = 2.dp)
                all.isEmpty() -> Text(
                    "No results written as t(df) = x, F(df1, df2) = x, χ²(df) = x, r(df) = x or z = x with a p-value were found in the paper's text.",
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
                else -> {
                    val bad = all.count { it.verdict == StatVerdict.INCONSISTENT }
                    val errors = all.count { it.verdict == StatVerdict.DECISION_ERROR }
                    var s = if (all.size == 1) "1 result" else "${all.size} results"
                    s += if (bad + errors == 0) ", all consistent" else
                        (if (bad > 0) ", $bad inconsistent" else "") + (if (errors == 1) ", 1 decision error" else if (errors > 1) ", $errors decision errors" else "")
                    Text(s, style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
                    LazyColumn(Modifier.heightIn(max = 460.dp).padding(vertical = 8.dp)) {
                        itemsIndexed(all) { i, r ->
                            val (icon, tint) = when (r.verdict) {
                                StatVerdict.CONSISTENT, StatVerdict.CONSISTENT_ONE_TAILED -> Icons.Filled.CheckCircle to Color(0xFF2E7D32)
                                StatVerdict.INCONSISTENT -> Icons.Filled.Warning to Color(0xFFE08A00)
                                StatVerdict.DECISION_ERROR -> Icons.Filled.Error to MaterialTheme.colorScheme.error
                            }
                            Row(
                                Modifier.fillMaxWidth().clickable { onShow(r.text.split(Regex("\\s+")).joinToString(" ")) }
                                    .padding(vertical = 8.dp).testTag("statcheck-row-$i"),
                                verticalAlignment = Alignment.Top,
                            ) {
                                Icon(icon, statVerdictName(r.verdict), tint = tint, modifier = Modifier.size(20.dp))
                                Spacer(Modifier.width(10.dp))
                                Column {
                                    Text(r.text.split(Regex("\\s+")).joinToString(" "), style = MaterialTheme.typography.bodyMedium)
                                    Text("${statVerdictName(r.verdict)} · recomputed ${statP(r.computedP)}",
                                        style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                                }
                            }
                        }
                    }
                }
            }
            Text(
                "Each p-value recomputed from its test statistic (two-tailed for t, r and z), allowing for the rounding of both. A decision error is an inconsistency that changes significance at .05. Tables, and mistakes in the reading view's text (a lost minus sign), can mislead: check against the PDF.",
                style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
    }
}
