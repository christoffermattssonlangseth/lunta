// The pairing page (pair.html): opened by Pair with Lunta in the panels, and after an update when
// Lunta asks for pairing. The requests go through the background (background.js, pairing.js).
const $ = (s) => document.querySelector(s);
const ask = (msg) => new Promise((resolve) => {
  try {
    chrome.runtime.sendMessage(msg, (r) => resolve(r || { error: (chrome.runtime.lastError && chrome.runtime.lastError.message) || "The extension didn’t answer." }));
  } catch (e) { resolve({ error: String(e.message || e) }); }
});

function say(text, kind) {
  const m = $(".out");
  m.textContent = text || "";
  m.className = "msg out" + (kind ? " " + kind : "");
}

function show(which) {
  $(".checking").hidden = true;
  ["offline", "old", "unpaired", "paired"].forEach((k) => { $("." + k).hidden = k !== which; });
}

async function refresh() {
  const s = await ask({ type: "pairStatus" });
  if (s.error) { show("offline"); say(s.error, "err"); return; }
  show(s.app === "offline" ? "offline" : s.app === "old" ? "old" : s.paired ? "paired" : "unpaired");
  if (s.app === "running" && !s.paired) $(".code").focus();
}

$(".retry").onclick = () => { say(""); refresh(); };

$(".begin").onclick = async () => {
  $(".begin").disabled = true;
  const r = await ask({ type: "pairBegin" });
  $(".begin").disabled = false;
  if (r.error) { say(r.error, "err"); return; }
  say("Lunta shows the code now. Type it here.");
  $(".code").focus();
};

$(".code").oninput = () => {
  const digits = $(".code").value.replace(/\D/g, "").slice(0, 6);
  $(".pair").disabled = digits.length !== 6;
};
$(".code").onkeydown = (e) => { if (e.key === "Enter" && !$(".pair").disabled) $(".pair").click(); };

$(".pair").onclick = async () => {
  $(".pair").disabled = true;
  say("Pairing…");
  const r = await ask({ type: "pairFinish", code: $(".code").value });
  if (r.error) {
    say(r.error, "err");
    $(".code").select();
    $(".pair").disabled = false;
    return;
  }
  $(".code").value = "";
  say("");
  show("paired");
};

$(".unpair").onclick = async () => {
  await ask({ type: "pairForget" });
  say("Unpaired. Lunta’s panel asks you to pair again before it saves anything.");
  show("unpaired");
};

refresh();
