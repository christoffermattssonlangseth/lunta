package app.lunta.ui

import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.content.Intent
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.Image
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.*
import androidx.compose.ui.state.ToggleableState
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import app.lunta.AppModel
import app.lunta.Onboarding
import app.lunta.OnboardingDevice
import app.lunta.R
import app.lunta.StorageKind
import app.lunta.data.LibraryMode

/** First run: which devices Lunta will be used on (step 1), then where to keep the library (step 2). */
@Composable
fun SetupScreen(model: AppModel) {
    var step by rememberSaveable { mutableIntStateOf(1) }
    var ids by rememberSaveable { mutableStateOf(Onboarding.encode(setOf(Onboarding.current))) }
    val selected = Onboarding.decode(ids)
    BackHandler(enabled = step == 2) { step = 1 }
    Column(
        Modifier.fillMaxSize().systemBarsPadding().verticalScroll(rememberScrollState()).padding(24.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        Spacer(Modifier.height(16.dp))
        Image(painterResource(R.drawable.ic_launcher_art), null, Modifier.size(72.dp).clip(RoundedCornerShape(18.dp)))
        Spacer(Modifier.height(20.dp))
        if (step == 1) {
            DeviceStep(
                selected,
                onToggle = { d -> ids = Onboarding.encode(if (d in selected) selected - d else selected + d) },
                onContinue = { step = 2 },
                onJustThis = { ids = Onboarding.encode(setOf(Onboarding.current)); step = 2 },
            )
        } else {
            RecommendationStep(model, selected, settingsMode = false, onBack = { step = 1 }, onClose = {})
        }
    }
}

/** Settings › "Using Lunta on more devices?" › Choose Devices…: steps 1 and 2 for the open library. */
@Composable
fun ChooseDevicesDialog(model: AppModel, onDismiss: () -> Unit) {
    var step by rememberSaveable { mutableIntStateOf(1) }
    var ids by rememberSaveable { mutableStateOf(Onboarding.encode(setOf(Onboarding.current))) }
    val selected = Onboarding.decode(ids)
    FullScreenDialog(onDismiss = { if (step == 2) step = 1 else onDismiss() }) {
        if (step == 1) {
            DeviceStep(
                selected,
                onToggle = { d -> ids = Onboarding.encode(if (d in selected) selected - d else selected + d) },
                onContinue = { step = 2 },
                onJustThis = { ids = Onboarding.encode(setOf(Onboarding.current)); step = 2 },
            )
            TextButton(onDismiss, Modifier.fillMaxWidth()) { Text("Cancel") }
        } else {
            RecommendationStep(model, selected, settingsMode = true, onBack = { step = 1 }, onClose = onDismiss)
        }
    }
}

/** "On your other devices", once a Google Drive library chosen in onboarding is open. */
@Composable
fun OtherDevicesChecklistDialog(model: AppModel) {
    val devices = model.checklistDevices
    FullScreenDialog(onDismiss = { model.checklistDone() }) {
        if (model.syncing) {
            Row(Modifier.fillMaxWidth().padding(bottom = 16.dp), verticalAlignment = Alignment.CenterVertically) {
                CircularProgressIndicator(Modifier.size(18.dp), strokeWidth = 2.dp)
                Spacer(Modifier.width(12.dp))
                Text(Onboarding.LOOKING, style = MaterialTheme.typography.bodyMedium)
            }
        } else if (model.papers.isNotEmpty()) {
            Text(
                Onboarding.found(model.papers.size), Modifier.fillMaxWidth().padding(bottom = 16.dp),
                style = MaterialTheme.typography.bodyLarge, color = MaterialTheme.colorScheme.primary,
            )
        }
        Checklist(devices, StorageKind.DRIVE)
        Spacer(Modifier.height(16.dp))
        Button({ model.checklistDone() }, Modifier.fillMaxWidth()) { Text("Done") }
    }
}

@Composable
private fun FullScreenDialog(onDismiss: () -> Unit, content: @Composable ColumnScope.() -> Unit) {
    Dialog(onDismiss, DialogProperties(usePlatformDefaultWidth = false)) {
        Surface(Modifier.fillMaxSize(), color = MaterialTheme.colorScheme.background) {
            Column(
                Modifier.fillMaxSize().systemBarsPadding().verticalScroll(rememberScrollState()).padding(24.dp),
                content = content,
            )
        }
    }
}

private fun icon(d: OnboardingDevice): ImageVector = when (d) {
    OnboardingDevice.IPHONE -> Icons.Filled.PhoneIphone
    OnboardingDevice.MAC -> Icons.Filled.LaptopMac
    OnboardingDevice.WINDOWS -> Icons.Filled.DesktopWindows
    OnboardingDevice.LINUX -> Icons.Filled.Computer
    OnboardingDevice.ANDROID -> Icons.Filled.PhoneAndroid
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun DeviceStep(
    selected: Set<OnboardingDevice>, onToggle: (OnboardingDevice) -> Unit, onContinue: () -> Unit, onJustThis: () -> Unit,
) {
    Text(
        Onboarding.STEP1_TITLE, Modifier.fillMaxWidth().semantics { heading() },
        style = MaterialTheme.typography.headlineSmall, textAlign = TextAlign.Center,
    )
    Spacer(Modifier.height(8.dp))
    Text(
        Onboarding.STEP1_SUB, Modifier.fillMaxWidth(),
        style = MaterialTheme.typography.bodyLarge, color = MaterialTheme.colorScheme.onSurfaceVariant, textAlign = TextAlign.Center,
    )
    Spacer(Modifier.height(20.dp))
    FlowRow(
        Modifier.fillMaxWidth(),
        horizontalArrangement = Arrangement.spacedBy(8.dp, Alignment.CenterHorizontally),
        verticalArrangement = Arrangement.spacedBy(4.dp),
    ) {
        for (d in OnboardingDevice.entries) {
            val isCurrent = d == Onboarding.current
            FilterChip(
                selected = isCurrent || d in selected,
                onClick = { if (!isCurrent) onToggle(d) },
                label = {
                    if (isCurrent) {
                        Column(Modifier.padding(vertical = 4.dp)) {
                            Text(d.label)
                            Text(Onboarding.THIS_DEVICE_CAPTION, style = MaterialTheme.typography.labelSmall)
                        }
                    } else Text(d.label)
                },
                leadingIcon = { Icon(icon(d), null, Modifier.size(FilterChipDefaults.IconSize)) },
                modifier = if (isCurrent) Modifier.clearAndSetSemantics {
                    contentDescription = Onboarding.currentChipDescription
                    role = Role.Checkbox
                    toggleableState = ToggleableState.On
                } else Modifier,
            )
        }
    }
    Spacer(Modifier.height(24.dp))
    Button(onContinue, Modifier.fillMaxWidth()) { Text(Onboarding.CONTINUE) }
    TextButton(onJustThis, Modifier.fillMaxWidth()) { Text(Onboarding.JUST_THIS) }
}

@Composable
private fun RecommendationStep(
    model: AppModel, selected: Set<OnboardingDevice>, settingsMode: Boolean, onBack: () -> Unit, onClose: () -> Unit,
) {
    val ctx = LocalContext.current
    val kind = Onboarding.kind(selected)   // on Android: THIS or DRIVE
    val signIn = { model.rememberChecklist(selected); onClose(); model.beginGoogleSignIn(ctx) }
    val keepHere = { model.chooseLocal() }

    if (settingsMode && (model.mode == LibraryMode.Drive || kind == StorageKind.THIS)) {
        // where the library is already works for these devices (Google Drive also suits one phone)
        val where = if (model.mode == LibraryMode.Drive) StorageKind.DRIVE else StorageKind.THIS
        Text(Onboarding.alreadyIn(where), Modifier.fillMaxWidth().semantics { heading() }, style = MaterialTheme.typography.titleLarge)
        if (Onboarding.others(selected).isNotEmpty()) {
            Spacer(Modifier.height(20.dp))
            Checklist(selected, StorageKind.DRIVE)
        }
        Spacer(Modifier.height(20.dp))
        Button(onClose, Modifier.fillMaxWidth()) { Text("Done") }
        TextButton(onBack, Modifier.fillMaxWidth()) { Text(Onboarding.BACK) }
        return
    }

    ElevatedCard(Modifier.fillMaxWidth()) {
        Column(Modifier.padding(20.dp)) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Icon(if (kind == StorageKind.DRIVE) Icons.Filled.Cloud else Icons.Filled.PhoneAndroid, null, tint = MaterialTheme.colorScheme.primary)
                Spacer(Modifier.width(12.dp))
                Text(
                    if (kind == StorageKind.DRIVE) Onboarding.DRIVE_TITLE else Onboarding.THIS_TITLE,
                    Modifier.semantics { heading() }, style = MaterialTheme.typography.titleLarge,
                )
            }
            Spacer(Modifier.height(8.dp))
            if (kind == StorageKind.DRIVE) {
                Text(Onboarding.driveWhy(selected), style = MaterialTheme.typography.bodyMedium)
                Spacer(Modifier.height(8.dp))
                Text(Onboarding.DRIVE_NEED, style = MaterialTheme.typography.bodyMedium)
                if (!settingsMode && Onboarding.hasApple(selected)) {
                    // the Apple apps must choose Google Drive too (the checklist below says so in settings)
                    Spacer(Modifier.height(8.dp))
                    for (d in Onboarding.others(selected).filter { it.apple }) {
                        Text("${d.label}: ${Onboarding.line(d, kind)}", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                    }
                    Spacer(Modifier.height(4.dp))
                    Text(Onboarding.ALREADY_USING_ICLOUD, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                }
                if (settingsMode) {
                    // a library on this phone: moved to Google Drive (AppModel.runMove), or another one chosen
                    Spacer(Modifier.height(12.dp))
                    Text(
                        "Move this library to Google Drive: Lunta copies it there and opens it, and the copy on this phone is kept as it is. " +
                            "If your other devices already keep a library in Google Drive, Lunta offers to open that one instead (it doesn’t combine two libraries).",
                        style = MaterialTheme.typography.bodyMedium,
                    )
                    ClientIdNote(model)
                    Spacer(Modifier.height(16.dp))
                    Button({ model.rememberChecklist(selected); onClose(); model.askMoveToDrive() }, Modifier.fillMaxWidth(), enabled = model.canMoveToDrive) {
                        Text(app.lunta.LibraryMove.BUTTON)
                    }
                    OutlinedButton({ onClose(); model.leaveLibrary(false) }, Modifier.fillMaxWidth()) {
                        Text("Choose another library")
                    }
                } else {
                    ClientIdNote(model)
                    Spacer(Modifier.height(16.dp))
                    Button(signIn, Modifier.fillMaxWidth()) { Text(Onboarding.DRIVE_BUTTON) }
                }
            } else {
                Text(Onboarding.THIS_WHY, style = MaterialTheme.typography.bodyMedium)
                Spacer(Modifier.height(16.dp))
                Button(keepHere, Modifier.fillMaxWidth()) { Text(Onboarding.CONTINUE) }
            }
        }
    }
    if (settingsMode) {
        Spacer(Modifier.height(20.dp))
        Checklist(selected, kind)
        Spacer(Modifier.height(16.dp))
        Button(onClose, Modifier.fillMaxWidth()) { Text("Done") }
    } else {
        Spacer(Modifier.height(16.dp))
        Text(Onboarding.OTHER_CHOICES, Modifier.fillMaxWidth(), style = MaterialTheme.typography.labelLarge, color = MaterialTheme.colorScheme.onSurfaceVariant)
        if (kind == StorageKind.DRIVE) {
            TextButton(keepHere) { Text(Onboarding.KEEP_ON_THIS_PHONE) }
        } else {
            TextButton(signIn) { Text(Onboarding.USE_DRIVE_INSTEAD) }
            ClientIdNote(model)
        }
        Spacer(Modifier.height(16.dp))
        Text(Onboarding.FOOTER, Modifier.fillMaxWidth(), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant, textAlign = TextAlign.Center)
    }
    TextButton(onBack, Modifier.fillMaxWidth()) { Text(Onboarding.BACK) }
}

@Composable
private fun ClientIdNote(model: AppModel) {
    if (!model.clientIdMissing) return
    Spacer(Modifier.height(10.dp))
    Text(
        "Sign-in isn't available in this build: no Google OAuth client id was set (android/local.properties, lunta.googleClientId).",
        style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.tertiary,
    )
}

/** The lines for the other devices, with Copy and Share…. */
@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun Checklist(selected: Set<OnboardingDevice>, kind: StorageKind) {
    val ctx = LocalContext.current
    val others = Onboarding.others(selected)
    if (others.isEmpty()) return
    Text(Onboarding.CHECKLIST_TITLE, Modifier.semantics { heading() }, style = MaterialTheme.typography.titleLarge)
    Text(Onboarding.CHECKLIST_SUB, style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
    Spacer(Modifier.height(12.dp))
    for (d in others) {
        Row(Modifier.fillMaxWidth().padding(vertical = 6.dp).semantics(mergeDescendants = true) {}) {
            Icon(icon(d), null, Modifier.padding(top = 2.dp), tint = MaterialTheme.colorScheme.primary)
            Spacer(Modifier.width(12.dp))
            Column {
                Text(d.label, style = MaterialTheme.typography.titleSmall)
                Text(Onboarding.line(d, kind), style = MaterialTheme.typography.bodyMedium)
            }
        }
    }
    if (Onboarding.showsAlreadyUsing(selected, kind)) {
        Spacer(Modifier.height(8.dp))
        Text(Onboarding.ALREADY_USING_ICLOUD, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
    }
    Spacer(Modifier.height(12.dp))
    val text = Onboarding.shareText(selected, kind)
    FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        OutlinedButton({ copy(ctx, text) }) {
            Icon(Icons.Filled.ContentCopy, null, Modifier.size(18.dp))
            Spacer(Modifier.width(8.dp))
            Text("Copy")
        }
        OutlinedButton({
            val send = Intent(Intent.ACTION_SEND).apply { type = "text/plain"; putExtra(Intent.EXTRA_TEXT, text) }
            ctx.startActivity(Intent.createChooser(send, null))
        }) {
            Icon(Icons.Filled.Share, null, Modifier.size(18.dp))
            Spacer(Modifier.width(8.dp))
            Text("Share…")
        }
    }
}

private fun copy(ctx: Context, text: String) {
    (ctx.getSystemService(Context.CLIPBOARD_SERVICE) as ClipboardManager).setPrimaryClip(ClipData.newPlainText("Lunta", text))
}
