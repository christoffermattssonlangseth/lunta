package app.lunta.listen

/**
 * Which of the phone's text-to-speech voices Listen may use. A voice that needs the internet sends
 * the paper's text to the speech engine's servers (Google's, for Google Speech Services), so those
 * are left out unless the user allows them ("Allow Voices That Use the Internet", off by default).
 * Plain functions over [Facts] so they are unit-tested (VoicePickTest); Narrator reads the facts
 * from android.speech.tts.Voice.
 */
object VoicePick {
    /** What matters about one voice: android.speech.tts.Voice's name, locale, network need, whether it is installed, quality. */
    data class Facts(
        val name: String,
        val language: String,
        val country: String,
        val network: Boolean,
        val installed: Boolean,
        val quality: Int,
    )

    /** What the phone has for a language. */
    enum class Found { Voice, OnlineOnly, None }

    /** The languages a two-letter code stands for in Android's locales (Norwegian Bokmål is nb or no). */
    fun codes(code: String): Set<String> = if (code == "nb" || code == "no") setOf("nb", "no") else setOf(code)

    /** The region a language is read in when the paper doesn't say (sv → SE). */
    fun homeRegion(code: String): String =
        mapOf("sv" to "SE", "da" to "DK", "nb" to "NO", "no" to "NO", "en" to "US")[code] ?: code.uppercase()

    /**
     * The installed voices for [code] Listen may use, best first: its home region, on the phone
     * rather than online, then quality. Voices that need the internet only when [allowNetwork].
     */
    fun usable(voices: List<Facts>, code: String, allowNetwork: Boolean): List<Facts> {
        val langs = codes(code)
        val region = homeRegion(code)
        return voices
            .filter { it.language in langs && it.installed && (allowNetwork || !it.network) }
            .sortedWith(compareByDescending<Facts> { it.country == region }
                .thenByDescending { !it.network }
                .thenByDescending { it.quality })
    }

    /** Whether the phone has a voice for [code] that may be used, only ones that need the internet, or none. */
    fun found(voices: List<Facts>, code: String, allowNetwork: Boolean): Found = when {
        usable(voices, code, allowNetwork).isNotEmpty() -> Found.Voice
        usable(voices, code, allowNetwork = true).isNotEmpty() -> Found.OnlineOnly
        else -> Found.None
    }

    /** The voice to use: the one picked before for the language ([saved]) if it may still be used, else the best. */
    fun choose(usable: List<Facts>, saved: String?): Facts? = usable.firstOrNull { it.name == saved } ?: usable.firstOrNull()

    /**
     * Whether the voice the engine will actually speak with ([current], null when the engine doesn't
     * say) may be used. An unknown voice is refused unless voices that use the internet are allowed:
     * it might be one.
     */
    fun mayUse(current: Facts?, allowNetwork: Boolean): Boolean =
        allowNetwork || (current != null && !current.network && current.installed)
}
