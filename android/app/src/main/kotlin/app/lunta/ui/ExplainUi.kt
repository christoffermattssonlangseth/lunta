package app.lunta.ui

import android.content.Intent
import android.net.Uri
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.unit.dp
import app.lunta.ai.OnDeviceAi
import app.lunta.data.Explanations
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import uniffi.lunta_core.AiTextListener
import uniffi.lunta_core.Annotation
import uniffi.lunta_core.AnnotationKind
import uniffi.lunta_core.AskPrompt
import uniffi.lunta_core.ChatTurn
import uniffi.lunta_core.Library
import uniffi.lunta_core.cloudModelProblem

// Explain (Explain.swift, desktop explain.ts): a selected passage or equation explained by the model
// on this phone, or by Claude, ChatGPT or another service with the reader's own API key, and kept in
// the paper as an explanation. A paper's text goes to a service only after the reader said yes for
// that paper and service; a paper kept away from AI isn't offered Explain at all.

/** The explanation's author when it is written on this phone (Assistant.swift's modelLabel). */
val phoneModelLabel: String get() = "${OnDeviceAi.model.name} · on this phone"

/** The Explanations part of Settings; [withDownload]: the on-device model's download too, when it is
 *  the choice and isn't ready (opened from the reader). */
@Composable
fun ExplanationSettings(withDownload: Boolean = false) {
    val ctx = LocalContext.current
    val ex = remember { OnDeviceAi.init(ctx); Explanations(ctx) }
    val scope = rememberCoroutineScope()
    var provider by remember { mutableStateOf(ex.provider) }
    var chatgptModel by remember { mutableStateOf(ex.chatgptModel) }
    var customName by remember { mutableStateOf(ex.customName) }
    var customUrl by remember { mutableStateOf(ex.customUrl) }
    var customModel by remember { mutableStateOf(ex.customModel) }
    var customFormat by remember { mutableStateOf(ex.customFormat) }
    var aboutMe by remember { mutableStateOf(ex.aboutMe) }
    // the key field is write-only: a saved key is never shown again
    var key by remember { mutableStateOf("") }
    var saved by remember { mutableStateOf<Boolean?>(null) }   // null: the Keystore couldn't say
    var hasChoices by remember { mutableStateOf(false) }
    var note by remember { mutableStateOf<String?>(null) }
    val service = remember(provider, customUrl) { ex.service }

    // a key typed for one service never follows a change of service or address
    LaunchedEffect(service) {
        key = ""; note = null
        if (service == null) { saved = false; hasChoices = false; return@LaunchedEffect }
        saved = withContext(Dispatchers.IO) { ex.key(service) }?.isNotEmpty()
        hasChoices = ex.hasChoices(service)
    }
    fun saveKey(value: String) {
        val s = service ?: return
        scope.launch {
            val error = withContext(Dispatchers.IO) { ex.setKey(s, value) }
            if (error != null) { note = "Couldn't update the API key."; return@launch }
            key = ""
            saved = value.isNotBlank()
            note = if (value.isNotBlank()) "Saved." else "Removed."
        }
    }

    Spacer(Modifier.height(24.dp))
    Text("Explanations", style = MaterialTheme.typography.titleLarge)
    Text(
        "Select a passage in the reading view and choose Explain. Lunta asks before sharing a paper with a service. The service may charge your account.",
        style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant,
    )
    Spacer(Modifier.height(8.dp))
    Text("Explain with", style = MaterialTheme.typography.titleSmall)
    val choices = buildList {
        if (OnDeviceAi.support != OnDeviceAi.Support.Unsupported || provider == "phone") add("phone" to "On this phone (${OnDeviceAi.model.name})")
        add("claude" to "Claude"); add("chatgpt" to "ChatGPT"); add("custom" to "Another service")
    }
    for ((k, label) in choices) {
        Row(Modifier.fillMaxWidth().clickable { provider = k; ex.provider = k }, verticalAlignment = Alignment.CenterVertically) {
            RadioButton(provider == k, { provider = k; ex.provider = k })
            Text(label, style = MaterialTheme.typography.bodyLarge)
        }
    }
    if (provider == "phone") {
        Text(
            if (OnDeviceAi.usable) "Written on this phone: nothing is sent anywhere."
            else OnDeviceAi.supportNote?.takeIf { OnDeviceAi.support != OnDeviceAi.Support.LowMemory } ?: "Download the model under On-device AI first.",
            style = MaterialTheme.typography.bodySmall,
            color = if (OnDeviceAi.usable) MaterialTheme.colorScheme.onSurfaceVariant else MaterialTheme.colorScheme.error,
        )
    }
    if (withDownload && provider == "phone" && !OnDeviceAi.usable) OnDeviceAiSettings()
    if (provider == "chatgpt") {
        OutlinedTextField(chatgptModel, { chatgptModel = it; ex.chatgptModel = it.trim() }, Modifier.fillMaxWidth(),
            label = { Text("OpenAI model") }, placeholder = { Text("gpt-6.2-astra") }, singleLine = true)
    }
    if (provider == "custom") {
        OutlinedTextField(customName, { customName = it; ex.customName = it.trim() }, Modifier.fillMaxWidth(),
            label = { Text("Name") }, placeholder = { Text("e.g. Codon") }, singleLine = true)
        OutlinedTextField(customUrl, { customUrl = it; ex.customUrl = it.trim() }, Modifier.fillMaxWidth(),
            label = { Text("API address") }, placeholder = { Text("https://…/v1") }, singleLine = true,
            keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Uri), isError = customUrl.isNotBlank() && service == null)
        if (customUrl.isNotBlank() && service == null) {
            Text("Use an HTTPS address, or HTTP on this phone or a local network.", style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.error)
        }
        OutlinedTextField(customModel, { customModel = it; ex.customModel = it.trim() }, Modifier.fillMaxWidth(),
            label = { Text("Model") }, placeholder = { Text("Model name at the service") }, singleLine = true)
        Row(verticalAlignment = Alignment.CenterVertically) {
            Text("API format", Modifier.weight(1f), style = MaterialTheme.typography.bodyLarge)
            for ((f, label) in listOf("openai" to "OpenAI", "anthropic" to "Anthropic")) {
                FilterChip(customFormat == f, { customFormat = f; ex.customFormat = f }, { Text(label) }, Modifier.padding(start = 6.dp))
            }
        }
    }
    if (provider != "phone") {
        OutlinedTextField(
            key, { key = it }, Modifier.fillMaxWidth(), label = { Text("API key") }, singleLine = true, enabled = service != null,
            placeholder = {
                Text(when {
                    saved == true -> "A key is saved on this phone"
                    provider == "claude" -> "sk-ant-…"
                    provider == "chatgpt" -> "sk-…"
                    else -> "If the service needs one"
                })
            },
            visualTransformation = PasswordVisualTransformation(),
            keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Password),
        )
        Row(verticalAlignment = Alignment.CenterVertically) {
            Text(
                note ?: when (saved) { true -> "A key is saved on this phone."; false -> "No key saved."; null -> "The phone's key store is unavailable." },
                Modifier.weight(1f), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
            if (key.isNotBlank()) TextButton({ saveKey(key) }) { Text("Save key") }
            else if (saved == true) TextButton({ saveKey("") }) { Text("Remove key") }
            val page = when (provider) { "claude" -> "https://console.anthropic.com/settings/keys"; "chatgpt" -> "https://platform.openai.com/api-keys"; else -> null }
            if (page != null) TextButton({ runCatching { ctx.startActivity(Intent(Intent.ACTION_VIEW, Uri.parse(page)).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)) } }) { Text("Get a key") }
        }
    }
    OutlinedTextField(aboutMe, { aboutMe = it; ex.aboutMe = it.trim() }, Modifier.fillMaxWidth(), label = { Text("About me") },
        placeholder = { Text("e.g. Neuroscientist, little statistics") }, minLines = 2, maxLines = 4)
    Text("The model gets this description with the passage so it can tailor the explanation to you.",
        style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
    if (service != null && hasChoices) {
        TextButton({ ex.forgetChoices(service); hasChoices = false }, contentPadding = PaddingValues(0.dp)) {
            Text("Ask again for all papers with ${ex.name}")
        }
    }
}

/** Settings › Explanations opened from the reader (Explain before a service is set up), with the
 *  on-device model's download when that is the choice. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun ExplanationSettingsSheet(onDismiss: () -> Unit) {
    ModalBottomSheet(onDismiss) {
        Column(Modifier.verticalScroll(rememberScrollState()).padding(horizontal = 24.dp).padding(bottom = 32.dp)) {
            ExplanationSettings(withDownload = true)
            Spacer(Modifier.height(12.dp))
            Button(onDismiss, Modifier.align(Alignment.End)) { Text("Done") }
        }
    }
}

/** The question before a paper's text first goes to a service; [reply] gets yes, no (remembered) or
 *  null (dismissed: the paper stays undecided). */
class ExplainConsentAsk(val name: String, val recipient: String, val reply: CompletableDeferred<Boolean?>)

@Composable
fun ExplainConsentDialog(ask: ExplainConsentAsk, onDone: () -> Unit) {
    fun answer(v: Boolean?) { ask.reply.complete(v); onDone() }
    AlertDialog(
        onDismissRequest = { answer(null) },
        title = { Text("Explain with ${ask.name}?") },
        text = {
            Column {
                Text("The passage, the text around it and the paper's title and abstract go to ${ask.recipient}.")
                Spacer(Modifier.height(8.dp))
                Text("If you filled in About me, that goes too. You can reset this choice in Settings › Explanations.",
                    style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
            }
        },
        confirmButton = { TextButton({ answer(true) }) { Text("Explain") } },
        dismissButton = { TextButton({ answer(false) }) { Text("Not for This Paper") } },
    )
}

/** Explains with the model on this phone and keeps the explanation (the core does both for a service:
 *  Library.explainPassage). */
internal suspend fun explainOnPhone(lib: Library, paper: String, quote: String, start: Int, prefix: String, suffix: String,
                                    aboutMe: String, equation: String): Annotation {
    val req = withContext(Dispatchers.IO) { lib.explanationPrompt(paper, quote, start.toULong(), aboutMe, equation) }
    val engine = OnDeviceAi.engine() ?: throw Exception(OnDeviceAi.supportNote ?: "The model couldn't be loaded.")
    val text = withContext(Dispatchers.IO) {
        engine.answer(AskPrompt(req.instructions, listOf(ChatTurn("user", req.prompt)), emptyList()), object : AiTextListener {
            override fun onText(text: String) = true
        })
    }.trim()
    if (text.isEmpty()) throw Exception("The model gave no explanation of that passage. Try again, or select a shorter passage.")
    return withContext(Dispatchers.IO) {
        lib.saveAnnotation(Annotation("", paper, AnnotationKind.EXPLANATION, phoneModelLabel, "epub", start.toString(),
            quote, prefix, suffix, text, 0, 0, spans = ""))
    }
}

/** What Settings still needs before [ex]'s service can answer (with its saved [key]), or null. */
internal fun explainSetupProblem(ex: Explanations, key: String): String? =
    if (ex.service == null) "Set up ${ex.name} in Settings › Explanations." else cloudModelProblem(ex.model(key))

/** The core's error as the reader should see it (without "network error: "). */
internal fun explainFailure(e: Throwable): String =
    (e.message ?: "$e").removePrefix("network error: ").removePrefix("not found: ").ifBlank { "Couldn't explain the passage." }
