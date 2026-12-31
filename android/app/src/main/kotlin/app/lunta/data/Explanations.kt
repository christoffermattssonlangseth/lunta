package app.lunta.data

import android.content.Context
import androidx.core.content.edit
import uniffi.lunta_core.CloudModel
import java.net.URI

/**
 * Settings › Explanations (ExplainModels.swift, desktop explain.rs): who writes Explain's
 * explanations, the model on this phone or a service with the reader's own API key (Claude,
 * ChatGPT, or another service that speaks OpenAI's or Anthropic's API), and the papers the reader
 * has let each service read. A key lives only in its [TokenVault] (the Android Keystore), one per
 * service, never in these preferences and never in a log. Another service's key and permissions
 * belong to its address (scheme, host, port), so pointing Lunta somewhere else asks again.
 */
class Explanations(private val context: Context) {
    private val p = context.getSharedPreferences("lunta-explain", Context.MODE_PRIVATE)

    /** "phone" (the on-device model, app/lunta/ai), "claude", "chatgpt" or "custom". */
    var provider: String
        get() = p.getString("provider", "phone")!!.takeIf { it in PROVIDERS } ?: "phone"
        set(v) = p.edit { putString("provider", v) }
    /** ChatGPT's model ("" = the core's default). */
    var chatgptModel: String
        get() = p.getString("chatgptModel", "")!!
        set(v) = p.edit { putString("chatgptModel", v) }
    var customName: String
        get() = p.getString("customName", "")!!
        set(v) = p.edit { putString("customName", v) }
    var customUrl: String
        get() = p.getString("customUrl", "")!!
        set(v) = p.edit { putString("customUrl", v) }
    var customModel: String
        get() = p.getString("customModel", "")!!
        set(v) = p.edit { putString("customModel", v) }
    /** "openai" (Chat Completions) or "anthropic" (Messages). */
    var customFormat: String
        get() = p.getString("customFormat", "openai")!!.takeIf { it == "openai" || it == "anthropic" } ?: "openai"
        set(v) = p.edit { putString("customFormat", v) }
    /** The reader's note on themselves, given to the model so explanations fit what they know. */
    var aboutMe: String
        get() = p.getString("aboutMe", "")!!
        set(v) = p.edit { putString("aboutMe", v) }

    /** What a key and the papers' permissions belong to; null for the phone, or an unusable address. */
    val service: String?
        get() = when (provider) {
            "claude", "chatgpt" -> provider
            "custom" -> customOrigin(customUrl)?.let { "custom $it" }
            else -> null
        }

    /** As shown with the explanation and in "Explaining with …" (CloudModel.display_name). */
    val name: String
        get() = when (provider) {
            "claude" -> "Claude"
            "chatgpt" -> "ChatGPT"
            else -> customName.trim().ifEmpty { "Another Service" }
        }

    /** Who the paper's text goes to. */
    val recipient: String
        get() = when (provider) {
            "claude" -> "Anthropic"
            "chatgpt" -> "OpenAI"
            else -> customOrigin(customUrl) ?: "the service"
        }

    /** The service as the core calls it, with [key] (read from the vault just before). */
    fun model(key: String): CloudModel = CloudModel(
        provider, key,
        when (provider) { "chatgpt" -> chatgptModel.trim(); "custom" -> customModel.trim(); else -> "" },
        customUrl.trim(), customFormat, customName.trim(),
    )

    // ---- keys (blocking: call off the main thread) ----

    private fun vault(service: String) = TokenVault.forExplanation(context, service)

    /** The saved key, "" if none; null if the Keystore couldn't give it back. */
    fun key(service: String): String? = vault(service).read().let { if (it.error != null) null else it.value ?: "" }

    /** Saves the key ("" removes it); an error, or null. */
    fun setKey(service: String, key: String): String? =
        if (key.isBlank()) vault(service).delete() else vault(service).write(key.trim())

    // ---- the reader's yes or no, per service and paper ----

    fun consent(service: String, paper: String): Boolean? =
        consentKey(service, paper).let { if (p.contains(it)) p.getBoolean(it, false) else null }

    fun setConsent(service: String, paper: String, allow: Boolean) = p.edit { putBoolean(consentKey(service, paper), allow) }

    /** Whether any paper has been answered for [service] (Settings offers to ask again). */
    fun hasChoices(service: String): Boolean = p.all.keys.any { it.startsWith(consentPrefix(service)) }

    /** Ask again for all papers with [service]. */
    fun forgetChoices(service: String) = p.edit { p.all.keys.filter { it.startsWith(consentPrefix(service)) }.forEach { remove(it) } }

    private fun consentPrefix(service: String) = "consent\u0000$service\u0000"
    private fun consentKey(service: String, paper: String) = consentPrefix(service) + paper

    companion object {
        val PROVIDERS = listOf("phone", "claude", "chatgpt", "custom")

        /** Another service's scheme, host and port: https, or plain http only to this phone or a
         *  local network, so a key and a paper's text don't cross the internet unencrypted. */
        fun customOrigin(url: String): String? {
            val u = runCatching { URI(url.trim()) }.getOrNull() ?: return null
            val scheme = u.scheme?.lowercase() ?: return null
            val host = u.host?.lowercase()?.takeIf { it.isNotEmpty() } ?: return null
            if (u.rawUserInfo != null) return null
            if (scheme != "https" && !(scheme == "http" && isLocal(host))) return null
            val port = u.port.takeIf { it != -1 && !(scheme == "https" && it == 443) && !(scheme == "http" && it == 80) }
            return "$scheme://$host" + (port?.let { ":$it" } ?: "")
        }

        private fun isLocal(host: String): Boolean {
            if (host == "localhost" || host == "[::1]" || host.endsWith(".local")) return true
            val parts = host.split(".")
            val n = parts.mapNotNull { it.toIntOrNull() }
            if (parts.size != 4 || n.size != 4) return false
            return n[0] == 10 || n[0] == 127 || (n[0] == 192 && n[1] == 168) || (n[0] == 172 && n[1] in 16..31)
        }
    }
}
