package app.lunta.listen

import app.lunta.listen.VoicePick.Facts
import app.lunta.listen.VoicePick.Found
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class VoicePickTest {
    private fun v(name: String, lang: String, country: String, network: Boolean = false, installed: Boolean = true, quality: Int = 300) =
        Facts(name, lang, country, network, installed, quality)

    // what Google Speech Services lists: local and -network variants, and not-yet-downloaded ones
    private val google = listOf(
        v("sv-se-x-lfs-network", "sv", "SE", network = true, quality = 400),
        v("sv-se-x-cmh-network", "sv", "SE", network = true, quality = 400),
        v("sv-SE-language", "sv", "SE", installed = false),
        v("en-us-x-tpf-local", "en", "US"),
        v("en-us-x-tpf-network", "en", "US", network = true, quality = 500),
        v("en-gb-x-gba-local", "en", "GB", quality = 400),
        v("nb-no-x-cfs-local", "nb", "NO"),
    )

    @Test fun networkVoicesAreLeftOutUnlessAllowed() {
        assertEquals(listOf("en-us-x-tpf-local", "en-gb-x-gba-local"), VoicePick.usable(google, "en", allowNetwork = false).map { it.name })
        assertEquals(listOf("en-us-x-tpf-local", "en-us-x-tpf-network", "en-gb-x-gba-local"), VoicePick.usable(google, "en", allowNetwork = true).map { it.name })
    }

    @Test fun swedishWithOnlyNetworkVoicesIsNotOffered() {
        assertTrue(VoicePick.usable(google, "sv", allowNetwork = false).isEmpty())
        assertEquals(Found.OnlineOnly, VoicePick.found(google, "sv", allowNetwork = false))
        assertEquals(Found.Voice, VoicePick.found(google, "sv", allowNetwork = true))
        assertEquals(Found.None, VoicePick.found(google, "da", allowNetwork = true))
        val offline = google + v("sv-se-x-afs-local", "sv", "SE", quality = 300)
        assertEquals(Found.Voice, VoicePick.found(offline, "sv", allowNetwork = false))
        assertEquals("sv-se-x-afs-local", VoicePick.choose(VoicePick.usable(offline, "sv", false), null)!!.name)
    }

    @Test fun norwegianIsNbOrNo() {
        assertEquals(listOf("nb-no-x-cfs-local"), VoicePick.usable(google, "no", false).map { it.name })
        assertEquals(listOf("nb-no-x-cfs-local"), VoicePick.usable(google, "nb", false).map { it.name })
    }

    @Test fun aSavedNetworkVoiceIsNotUsedOnceRefused() {
        val usable = VoicePick.usable(google, "en", allowNetwork = false)
        assertEquals("en-us-x-tpf-local", VoicePick.choose(usable, saved = "en-us-x-tpf-network")!!.name)
        assertEquals("en-gb-x-gba-local", VoicePick.choose(usable, saved = "en-gb-x-gba-local")!!.name)
        assertNull(VoicePick.choose(emptyList(), saved = "x"))
    }

    @Test fun theActualVoiceIsChecked() {
        assertTrue(VoicePick.mayUse(v("a", "en", "US"), allowNetwork = false))
        assertFalse(VoicePick.mayUse(v("a", "en", "US", network = true), allowNetwork = false))
        assertFalse(VoicePick.mayUse(v("a", "en", "US", installed = false), allowNetwork = false))
        assertFalse(VoicePick.mayUse(null, allowNetwork = false))   // the engine doesn't say: might be online
        assertTrue(VoicePick.mayUse(v("a", "en", "US", network = true), allowNetwork = true))
        assertTrue(VoicePick.mayUse(null, allowNetwork = true))
    }
}
