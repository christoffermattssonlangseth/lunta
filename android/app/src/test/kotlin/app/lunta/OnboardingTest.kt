package app.lunta

import app.lunta.OnboardingDevice.*
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class OnboardingTest {
    @Test fun androidAloneIsThisPhoneAndAnythingElseIsDrive() {
        assertEquals(StorageKind.THIS, Onboarding.kind(emptySet()))
        assertEquals(StorageKind.THIS, Onboarding.kind(setOf(ANDROID)))
        assertEquals(StorageKind.DRIVE, Onboarding.kind(setOf(MAC)))
        assertEquals(StorageKind.DRIVE, Onboarding.kind(setOf(IPHONE, MAC)))
        assertEquals(StorageKind.DRIVE, Onboarding.kind(setOf(WINDOWS)))
    }

    @Test fun driveWhyNamesWhatICloudDoesNotReach() {
        assertEquals("iCloud doesn’t reach Android, so all your devices use Google Drive.", Onboarding.driveWhy(setOf(MAC)))
        assertEquals("iCloud doesn’t reach Windows, Linux and Android, so all your devices use Google Drive.", Onboarding.driveWhy(setOf(IPHONE, LINUX, WINDOWS)))
        assertEquals("Google Drive keeps Windows and Android in sync.", Onboarding.driveWhy(setOf(WINDOWS)))
        assertEquals("Google Drive keeps Windows, Linux and Android in sync.", Onboarding.driveWhy(setOf(LINUX, WINDOWS)))
    }

    @Test fun checklistLinesAndShareText() {
        assertEquals(
            "Install Lunta from the App Store, open it and choose Google Drive, signed in with the same Google account.",
            Onboarding.line(IPHONE, StorageKind.DRIVE),
        )
        assertEquals(listOf(IPHONE, MAC), Onboarding.others(setOf(MAC, ANDROID, IPHONE)))
        assertTrue(Onboarding.showsAlreadyUsing(setOf(MAC), StorageKind.DRIVE))
        assertFalse(Onboarding.showsAlreadyUsing(setOf(WINDOWS), StorageKind.DRIVE))
        assertEquals(
            "Setting up Lunta on my other devices:\n" +
                "• Mac: Download Lunta from getlunta.app/download.html, open it and choose Google Drive, signed in with the same Google account.\n" +
                Onboarding.ALREADY_USING_ICLOUD,
            Onboarding.shareText(setOf(MAC, ANDROID), StorageKind.DRIVE),
        )
        assertEquals(
            "Setting up Lunta on my other devices:\n" +
                "• Linux: Download Lunta from getlunta.app/download.html, open it and choose Google Drive, signed in with the same Google account.",
            Onboarding.shareText(setOf(LINUX), StorageKind.DRIVE),
        )
    }

    @Test fun wordsAndStorage() {
        assertEquals("Keep it on this phone", Onboarding.THIS_TITLE)
        assertEquals("Android, this device", Onboarding.currentChipDescription)
        assertEquals("Found your library in Google Drive: 12 papers.", Onboarding.found(12))
        assertEquals(setOf(MAC, IPHONE), Onboarding.decode(Onboarding.encode(setOf(MAC, IPHONE))))
        assertEquals(emptySet<OnboardingDevice>(), Onboarding.decode(""))
    }
}
