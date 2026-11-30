import SwiftUI

// The first launch's questions, device first: which devices will you use Lunta on, then where the
// library should live for them (DevicePlan, StorageDecision.swift), then what to do on the other
// devices. Library Storage asks the same (DevicesHelperView) so a wrong choice can be put right.
// The desktop (desktop/src/onboarding.ts) and Android apps (Onboarding.kt) use the same words.

extension LuntaDevice {
    var icon: String {
        switch self {
        case .iphone: return "ipad.and.iphone"
        case .mac: return "laptopcomputer"
        case .windows: return "pc"
        case .linux: return "terminal"
        case .android: return "candybarphone"
        }
    }

    /// The device Lunta runs on.
    static var here: LuntaDevice {
        #if os(macOS)
        return .mac
        #else
        return .iphone
        #endif
    }

    static func plan(_ selected: Set<LuntaDevice>, iCloudAvailable: Bool) -> DevicePlan {
        DevicePlan(selected: selected, current: here, iCloudAvailable: iCloudAvailable, thisDevice: StorageText.thisDevice)
    }
}

/// "This Mac", "This iPhone" (only "this" capitalised: not "IPhone")
private var thisDeviceTitle: String { "T" + StorageText.thisDevice.dropFirst() }

/// "Just This Mac", "Just This iPhone"
private var justThis: String { "Just " + thisDeviceTitle }

// MARK: - Step 1: which devices?

/// The devices as chips: this one always on, the others toggled.
struct DeviceChips: View {
    @Binding var selected: Set<LuntaDevice>

    var body: some View {
        WrapLayout(spacing: 10) {
            ForEach(LuntaDevice.allCases, id: \.self) { d in chip(d) }
        }
    }

    private func chip(_ d: LuntaDevice) -> some View {
        let here = d == LuntaDevice.here
        let on = here || selected.contains(d)
        return Button {
            guard !here else { return }   // this device is always one of them
            if selected.contains(d) { selected.remove(d) } else { selected.insert(d) }
        } label: {
            HStack(spacing: 8) {
                Image(systemName: d.icon).imageScale(.medium)
                VStack(alignment: .leading, spacing: 0) {
                    Text(d.label).font(.body.weight(.medium))
                    if here { Text("This device").font(.caption2).foregroundStyle(on ? Color.white.opacity(0.9) : .secondary) }
                }
                if on { Image(systemName: "checkmark").font(.caption.weight(.bold)) }
            }
            .fixedSize(horizontal: false, vertical: true)
            .padding(.horizontal, 14).padding(.vertical, 9)
            .foregroundStyle(on ? Color.white : Color.primary)
            .background(Capsule().fill(on ? Color.luntaTealFill : Color.secondary.opacity(0.12)))
            .overlay(Capsule().strokeBorder(on ? Color.clear : Color.secondary.opacity(0.35)))
            .contentShape(Capsule())
        }
        .buttonStyle(.plain)
        .accessibilityLabel(here ? "\(d.label), this device" : d.label)
        .accessibilityAddTraits(on ? .isSelected : [])
        .accessibilityIdentifier("device.\(d.rawValue)")
    }
}

/// "Which devices will you use Lunta on?" with Continue and Just This Mac.
struct DeviceQuestion: View {
    @Binding var selected: Set<LuntaDevice>
    let next: () -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 18) {
            VStack(alignment: .leading, spacing: 8) {
                Text("Which devices will you use Lunta on?").font(.largeTitle.weight(.bold))
                    .fixedSize(horizontal: false, vertical: true)
                    .accessibilityAddTraits(.isHeader)
                Text("Choose all that apply. Lunta then suggests where to keep your library so that all of them see it.")
                    .foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
            }
            DeviceChips(selected: $selected)
            ViewThatFits(in: .horizontal) {
                HStack(spacing: 16) { just; Spacer(); go }
                VStack(alignment: .leading, spacing: 12) { go; just }
            }
        }
    }

    private var go: some View {
        Button("Continue") { next() }
            .buttonStyle(.borderedProminent).tint(.luntaTealFill)
            .keyboardShortcut(.defaultAction)
    }

    private var just: some View {
        Button(justThis) { selected = []; next() }
            .buttonStyle(.borderless)
    }
}

// MARK: - Step 2: where the library should live

/// The recommendation: what, why, what's needed, and its button.
struct PlanCard: View {
    let plan: DevicePlan
    let buttonTitle: String
    var busy = false
    var disabled = false
    let action: () -> Void
    /// Library Storage asks without the library's size; the first launch has none yet.
    var showsDriveNotes = true

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            Label(plan.title, systemImage: StorageText.icon(plan.storage))
                .font(.title2.weight(.bold)).fixedSize(horizontal: false, vertical: true)
                .accessibilityAddTraits(.isHeader)
            Text(plan.why).fixedSize(horizontal: false, vertical: true)
            if let need = plan.need {
                Text(need).font(.callout).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
            }
            if plan.storage == .googleDrive && showsDriveNotes {
                // (GoogleDriveClient.signInNote says what `need` says: Lunta sees only its own files)
                Text(StorageText.driveSpace(nil)).font(.footnote).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
            }
            HStack {
                Spacer(minLength: 0)
                if busy { ProgressView().controlSize(.small) }
                Button(buttonTitle, action: action)
                    .buttonStyle(.borderedProminent).tint(.luntaTealFill)
                    .disabled(busy || disabled)
                    .keyboardShortcut(.defaultAction)
                    .accessibilityIdentifier("plan.go")
            }
            if plan.storage == .googleDrive && plan.selected.contains(where: \.isApple) {
                DisclosureGroup {
                    Text("A Mac can keep the iCloud library and also sync it with Google Drive (Lunta › Also Sync with Google Drive…). Google Drive on every device is simpler.")
                        .font(.callout).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .padding(.top, 4)
                } label: {
                    Text("Already use iCloud on your Apple devices?").multilineTextAlignment(.leading)
                        .frame(maxWidth: .infinity, alignment: .leading)
                }
                .font(.callout)
            }
        }
        .padding(16)
        .background(RoundedRectangle(cornerRadius: 14).strokeBorder(Color.luntaTeal, lineWidth: 2))
    }
}

/// An alternative to the recommendation, one line under it.
struct OtherChoice: View {
    let title: String
    let note: String
    var disabled = false
    let action: () -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 2) {
            Button(title, action: action).buttonStyle(.borderless).disabled(disabled)
            Text(note).font(.footnote).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
        }
    }

    static func title(_ s: LibraryStorage) -> String {
        switch s {
        case .iCloud: return "Use iCloud Drive Instead"
        case .googleDrive: return "Use Google Drive Instead"
        case .device: return "Keep It Only on " + thisDeviceTitle
        case .folder: return "Another Folder… (OneDrive, a shared drive)"
        }
    }

    static func note(_ s: LibraryStorage, iCloudAvailable: Bool) -> String {
        switch s {
        case .iCloud: return iCloudAvailable ? "Syncs your Mac, iPhone and iPad only." : StorageText.iCloudUnavailable
        case .googleDrive: return "Syncs with Android, Windows and Linux too, or where you can’t use iCloud (a work Mac, say)."
        case .device: return "No syncing; you can move it later."
        case .folder: return "Keep the library in a folder you choose; OneDrive, Dropbox, Box or the network drive syncs it."
        }
    }
}

/// The first launch: which devices, then where the library should live. Shown on a device with no library yet.
struct StorageChoiceView: View {
    let recommended: LibraryStorage
    let iCloudAvailable: Bool
    /// The user chose (and, for Google Drive, signed in): open the library there.
    let onChosen: (LibraryStorage, DevicePlan) -> Void
    @State private var selected: Set<LuntaDevice> = []
    @State private var asked = false
    @ObservedObject private var drive = DriveLibrarySync.shared

    private var plan: DevicePlan { LuntaDevice.plan(selected, iCloudAvailable: iCloudAvailable) }

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 18) {
                if !asked {
                    DeviceQuestion(selected: $selected) { withAnimation { asked = true } }
                } else {
                    Button { withAnimation { asked = false } } label: { Label("Devices", systemImage: "chevron.left") }
                        .buttonStyle(.borderless)
                        .disabled(drive.signingIn)
                        .accessibilityLabel("Back to devices")
                    PlanCard(plan: plan, buttonTitle: plan.button, busy: drive.signingIn) { choose(plan.storage) }
                    if let e = drive.error {
                        Text(e).font(.callout).foregroundStyle(.red).fixedSize(horizontal: false, vertical: true)
                    }
                    others
                }
                Text(StorageText.privacy + " " + changeLater)
                    .font(.footnote).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
            }
            .padding(28)
            .frame(maxWidth: 620)
            .frame(maxWidth: .infinity)
        }
        .tint(.luntaTeal)
    }

    private var others: some View {
        VStack(alignment: .leading, spacing: 12) {
            Text("Other choices").font(.subheadline.weight(.semibold)).foregroundStyle(.secondary)
                .accessibilityAddTraits(.isHeader)
            ForEach(LibraryStorage.offered.filter { $0 != plan.storage && $0 != .folder }, id: \.self) { s in
                OtherChoice(title: OtherChoice.title(s), note: OtherChoice.note(s, iCloudAvailable: iCloudAvailable),
                            disabled: drive.signingIn || (s == .iCloud && !iCloudAvailable)) { choose(s) }
            }
            #if os(macOS)
            // a work Mac without iCloud or Google: a folder in OneDrive, SharePoint, Dropbox or on a network drive
            OtherChoice(title: OtherChoice.title(.folder), note: OtherChoice.note(.folder, iCloudAvailable: iCloudAvailable),
                        disabled: drive.signingIn) { Task { await chooseFolder() } }
            #endif
        }
    }

    private var changeLater: String {
        #if os(macOS)
        return "You can change this later: Lunta › Library Storage…"
        #else
        return "You can change this later in Library Storage, at the end of the library’s list."
        #endif
    }

    #if os(macOS)
    /// Another Folder…: pick it, and (an empty one) confirm starting a new library there.
    private func chooseFolder() async {
        guard let pick = await FolderChooser.choose(currentLibrary: nil) else { return }
        switch pick {
        case .refused(let t): FolderChooser.refuse(t)
        case .use(let url, let existing):
            if !existing, !FolderChooser.confirmNew(url) { return }
            ChosenFolder.save(url)
            onChosen(.folder, plan)
        }
    }
    #endif

    private func choose(_ s: LibraryStorage) {
        let p = plan
        if s == .googleDrive {
            Task { if await DriveLibrarySync.shared.signIn() { onChosen(.googleDrive, p) } }
        } else {
            onChosen(s, p)
        }
    }
}

// MARK: - Step 3: on the other devices

/// What to do on each of the other devices, to copy or send; with Google Drive, whether the first
/// sync found a library there.
struct OtherDevicesList: View {
    let plan: DevicePlan
    /// The place actually chosen (may differ from the plan's).
    let storage: LibraryStorage
    @EnvironmentObject var model: LibraryModel
    @ObservedObject private var drive = DriveLibrarySync.shared
    @State private var copied = false

    /// The plan with the place actually chosen: its lines say what to choose on the others.
    private var shown: DevicePlan? {
        switch storage {
        case .iCloud: return DevicePlan(selected: plan.selected.filter(\.isApple), current: plan.current, iCloudAvailable: true, thisDevice: plan.thisDevice)
        case .googleDrive:
            // Google Drive chosen for Apple devices only: the lines say Google Drive
            if plan.storage == .googleDrive { return plan }
            var p = plan; p.iCloudAvailable = false; return p
        default: return nil
        }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            if storage == .googleDrive && drive.active {
                if drive.lastSync == nil || (drive.syncing && model.counts.all == 0) {
                    HStack(spacing: 8) {
                        ProgressView().controlSize(.small)
                        Text("Looking for your library in Google Drive…").foregroundStyle(.secondary)
                    }
                } else if model.counts.all > 0 {
                    Label("Found your library in Google Drive: \(model.counts.all.formatted()) paper\(model.counts.all == 1 ? "" : "s").", systemImage: "checkmark.circle")
                        .foregroundStyle(Color.luntaTeal).fixedSize(horizontal: false, vertical: true)
                }
            }
            if let p = shown, !p.others.isEmpty {
                Text("On each of them:").font(.callout).foregroundStyle(.secondary)
                ForEach(p.others, id: \.self) { d in
                    HStack(alignment: .firstTextBaseline, spacing: 12) {
                        Image(systemName: d.icon).foregroundStyle(Color.luntaTeal).frame(minWidth: 28).accessibilityHidden(true)
                        VStack(alignment: .leading, spacing: 2) {
                            Text(d.label).font(.headline)
                            Text(p.line(d)).font(.callout).fixedSize(horizontal: false, vertical: true)
                        }
                    }
                    .accessibilityElement(children: .combine)
                }
                if let m = p.movingNote {
                    Text(m).font(.footnote).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
                }
                ViewThatFits(in: .horizontal) {
                    HStack(spacing: 16) { copy; ShareLink("Share…", item: p.shareText) }
                    VStack(alignment: .leading, spacing: 10) { copy; ShareLink("Share…", item: p.shareText) }
                }
                .buttonStyle(.bordered)
            }
        }
    }

    private var copy: some View {
        Button {
            guard let t = shown?.shareText else { return }
            #if os(macOS)
            NSPasteboard.general.clearContents(); NSPasteboard.general.setString(t, forType: .string)
            #else
            UIPasteboard.general.string = t
            #endif
            copied = true
        } label: { Label(copied ? "Copied" : "Copy", systemImage: copied ? "checkmark" : "doc.on.doc") }
    }
}

/// "On your other devices": after the first launch's choice, once the library is open.
struct OtherDevicesView: View {
    let plan: DevicePlan
    let storage: LibraryStorage
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        #if os(macOS)
        VStack(alignment: .leading, spacing: 0) {
            ScrollView { content.padding(28) }
            Divider()
            HStack { Spacer(); done }.padding(16)
        }
        .frame(width: 520).frame(minHeight: 360, maxHeight: 640)
        #else
        NavigationStack {
            ScrollView { content.padding(24) }
                .toolbar { ToolbarItem(placement: .confirmationAction) { done } }
                .navigationBarTitleDisplayMode(.inline)
        }
        #endif
    }

    private var content: some View {
        VStack(alignment: .leading, spacing: 16) {
            Text("On your other devices").font(.largeTitle.weight(.bold))
                .fixedSize(horizontal: false, vertical: true)
                .accessibilityAddTraits(.isHeader)
            OtherDevicesList(plan: plan, storage: storage)
        }
        .frame(maxWidth: 620, alignment: .leading)
        .frame(maxWidth: .infinity)
        .tint(.luntaTeal)
    }

    private var done: some View {
        Button("Done") { dismiss() }.keyboardShortcut(.defaultAction).tint(.luntaTeal)
    }

    /// Whether there's anything to say after choosing `storage` for `plan`.
    static func worthShowing(_ plan: DevicePlan, _ storage: LibraryStorage) -> Bool {
        (storage == .iCloud && plan.others.contains(where: \.isApple)) || (storage == .googleDrive && !plan.others.isEmpty)
    }
}

// MARK: - Library Storage: using Lunta on more devices?

/// Library Storage's helper: the device question again, and whether (and where) to move the library.
struct DevicesHelperView: View {
    let current: LibraryStorage
    let iCloudAvailable: Bool
    /// Move the library there (Library Storage's confirmation and move).
    let move: (LibraryStorage) -> Void
    let moveTitle: (LibraryStorage) -> String
    @Environment(\.dismiss) private var dismiss
    @State private var selected: Set<LuntaDevice> = []
    @State private var asked = false

    private var plan: DevicePlan { LuntaDevice.plan(selected, iCloudAvailable: iCloudAvailable) }

    var body: some View {
        #if os(macOS)
        VStack(alignment: .leading, spacing: 0) {
            ScrollView { content.padding(24) }
            Divider()
            HStack { Spacer(); Button("Done") { dismiss() } }.padding(14)
        }
        .frame(width: 520).frame(minHeight: 380, maxHeight: 640)
        #else
        NavigationStack {
            ScrollView { content.padding(20) }
                .navigationTitle("More Devices")
                .navigationBarTitleDisplayMode(.inline)
                .toolbar { ToolbarItem(placement: .confirmationAction) { Button("Done") { dismiss() } } }
        }
        #endif
    }

    private var content: some View {
        VStack(alignment: .leading, spacing: 18) {
            if !asked {
                DeviceQuestion(selected: $selected) { withAnimation { asked = true } }
            } else {
                Button { withAnimation { asked = false } } label: { Label("Devices", systemImage: "chevron.left") }
                    .buttonStyle(.borderless)
                    .accessibilityLabel("Back to devices")
                if let there = plan.alreadyThere(current) {
                    Label(there, systemImage: "checkmark.circle").font(.title3.weight(.semibold))
                        .foregroundStyle(Color.luntaTeal).fixedSize(horizontal: false, vertical: true)
                    if !plan.others.isEmpty {
                        Text("On your other devices").font(.headline).accessibilityAddTraits(.isHeader)
                        OtherDevicesList(plan: plan, storage: current == .googleDrive ? .googleDrive : plan.storage)
                    }
                } else {
                    PlanCard(plan: plan, buttonTitle: moveTitle(plan.storage),
                             disabled: plan.storage == .iCloud && !iCloudAvailable, action: {
                        let s = plan.storage
                        dismiss()
                        // the confirmation is Library Storage's, after the sheet has gone
                        DispatchQueue.main.asyncAfter(deadline: .now() + 0.4) { move(s) }
                    }, showsDriveNotes: false)
                    Text("Lunta copies your library there and leaves the old copy as it is.")
                        .font(.footnote).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
                    if !plan.others.isEmpty && plan.storage != .device {
                        Text("Then, on your other devices").font(.headline).accessibilityAddTraits(.isHeader)
                        OtherDevicesList(plan: plan, storage: plan.storage)
                    }
                }
            }
        }
        .frame(maxWidth: 620, alignment: .leading)
        .tint(.luntaTeal)
    }
}
