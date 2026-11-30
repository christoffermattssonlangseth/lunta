package app.lunta

/**
 * Device-first onboarding: which devices Lunta will be used on decides where the library is kept.
 * The same decision and words on every platform (Mac, iPhone, iPad, Windows, Linux, Android); here
 * the current device is always Android, "this phone". Pure Kotlin (OnboardingTest).
 */
enum class OnboardingDevice(val id: String, val label: String) {
    IPHONE("iphone", "iPhone or iPad"),
    MAC("mac", "Mac"),
    WINDOWS("windows", "Windows"),
    LINUX("linux", "Linux"),
    ANDROID("android", "Android");

    val apple: Boolean get() = this == IPHONE || this == MAC

    companion object {
        fun fromId(id: String): OnboardingDevice? = entries.firstOrNull { it.id == id }
    }
}

/** Where the library should be: only here, Google Drive on every device, or iCloud Drive (Apple only). */
enum class StorageKind { THIS, DRIVE, ICLOUD }

object Onboarding {
    val current = OnboardingDevice.ANDROID
    const val THIS_DEVICE = "this phone"

    const val STEP1_TITLE = "Which devices will you use Lunta on?"
    const val STEP1_SUB = "Choose all that apply. Lunta then suggests where to keep your library so that all of them see it."
    const val THIS_DEVICE_CAPTION = "This device"
    const val CONTINUE = "Continue"
    const val JUST_THIS = "Just This Phone"
    val currentChipDescription = "${current.label}, this device"

    const val DRIVE_TITLE = "Use Google Drive on every device"
    const val DRIVE_NEED = "Sign in with the same Google account on each device. Lunta keeps your library in a “Lunta” folder in your Drive and sees only its own files."
    const val DRIVE_BUTTON = "Sign In with Google…"
    const val THIS_TITLE = "Keep it on $THIS_DEVICE"
    const val THIS_WHY = "With one device there’s nothing to sync. If you may use Lunta on another device later, choose Google Drive now: Lunta for Android can’t move a library there yet."
    const val USE_DRIVE_INSTEAD = "Use Google Drive Instead"
    const val KEEP_ON_THIS_PHONE = "Keep It on This Phone"
    const val OTHER_CHOICES = "Other choices"
    const val BACK = "Back"
    const val FOOTER = "Lunta has no server and no account: your papers, highlights and notes go only to the place you choose."

    const val CHECKLIST_TITLE = "On your other devices"
    const val CHECKLIST_SUB = "On each of them:"
    const val LOOKING = "Looking for your library in Google Drive…"
    const val ALREADY_USING_ICLOUD =
        "Already using Lunta there with iCloud? Move it: on the Mac, Lunta › Library Storage… › Move to Google Drive…; on iPhone or iPad, Library Storage… at the end of the library’s list › Move to Google Drive…"

    const val HELPER_TITLE = "Using Lunta on more devices?"
    const val HELPER_TEXT = "Tell Lunta which devices you use and it says where your library should be, and how to move it."
    const val HELPER_BUTTON = "Choose Devices…"

    /** The chosen devices with the current one, which is always included. */
    fun withCurrent(selected: Set<OnboardingDevice>): Set<OnboardingDevice> = selected + current

    fun kind(selected: Set<OnboardingDevice>): StorageKind {
        val all = withCurrent(selected)
        return when {
            all == setOf(current) -> StorageKind.THIS
            all.any { it == OnboardingDevice.WINDOWS || it == OnboardingDevice.LINUX || it == OnboardingDevice.ANDROID } -> StorageKind.DRIVE
            else -> StorageKind.ICLOUD
        }
    }

    /** The other devices, in the chips' order. */
    fun others(selected: Set<OnboardingDevice>): List<OnboardingDevice> =
        OnboardingDevice.entries.filter { it in selected && it != current }

    fun hasApple(selected: Set<OnboardingDevice>): Boolean = selected.any { it.apple }

    /** "A", "A and B", "A, B and C". */
    fun joined(items: List<String>): String = when (items.size) {
        0 -> ""
        1 -> items[0]
        else -> items.dropLast(1).joinToString(", ") + " and " + items.last()
    }

    /** The drive card's why. */
    fun driveWhy(selected: Set<OnboardingDevice>): String {
        val all = OnboardingDevice.entries.filter { it in withCurrent(selected) }
        return if (all.any { it.apple }) {
            "iCloud doesn’t reach ${joined(all.filter { !it.apple }.map { it.label })}, so all your devices use Google Drive."
        } else {
            "Google Drive keeps ${joined(all.map { it.label })} in sync."
        }
    }

    fun choice(kind: StorageKind): String = when (kind) {
        StorageKind.ICLOUD -> "iCloud Drive (it finds your library by itself)"
        else -> "Google Drive, signed in with the same Google account"
    }

    /** The checklist's line for one other device. */
    fun line(device: OnboardingDevice, kind: StorageKind): String = when (device) {
        OnboardingDevice.IPHONE -> "Install Lunta from the App Store, open it and choose ${choice(kind)}."
        else -> "Download Lunta from getlunta.app/download.html, open it and choose ${choice(kind)}."
    }

    /** The "Already using Lunta there with iCloud?" line: for Google Drive with Apple devices among the others. */
    fun showsAlreadyUsing(selected: Set<OnboardingDevice>, kind: StorageKind): Boolean =
        kind == StorageKind.DRIVE && hasApple(selected)

    /** What Copy and Share… give. */
    fun shareText(selected: Set<OnboardingDevice>, kind: StorageKind): String = buildString {
        append("Setting up Lunta on my other devices:")
        for (d in others(selected)) append("\n• ${d.label}: ${line(d, kind)}")
        if (showsAlreadyUsing(selected, kind)) append("\n").append(ALREADY_USING_ICLOUD)
    }

    fun found(papers: Int): String = "Found your library in Google Drive: $papers ${if (papers == 1) "paper" else "papers"}."

    /** Settings › "Your library is already in …" when the recommendation is where the library is now. */
    fun alreadyIn(kind: StorageKind): String = when (kind) {
        StorageKind.DRIVE -> "Your library is already in Google Drive."
        StorageKind.ICLOUD -> "Your library is already in iCloud Drive."
        StorageKind.THIS -> "Your library is already on $THIS_DEVICE."
    }

    /** Devices kept in preferences as ids ("mac,iphone"). */
    fun encode(devices: Set<OnboardingDevice>): String = devices.joinToString(",") { it.id }
    fun decode(s: String): Set<OnboardingDevice> = s.split(',').mapNotNull { OnboardingDevice.fromId(it.trim()) }.toSet()
}
