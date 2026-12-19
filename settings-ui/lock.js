const invoke = window.__TAURI__.core.invoke;
const pwd = document.getElementById("password");
const errEl = document.getElementById("error");
const bio = document.getElementById("biometric");

let busy = false;
let bioLabel = "";
let bioUnavailable = false;

// Biometrics failed or vanished mid-session: hide the shortcut, keep the
// password prompt in focus, and explain what happened.
function fallBackToPassword(message) {
  bioUnavailable = true;
  bio.hidden = true;
  if (message) errEl.textContent = message;
  pwd.focus();
}

async function tryUnlock() {
  if (busy) return;
  const password = pwd.value;
  if (!password) { errEl.textContent = "Digite sua senha."; return; }
  busy = true;
  document.getElementById("unlock").disabled = true;
  document.getElementById("biometric").disabled = true;
  errEl.textContent = "";
  try {
    const ok = await invoke("unlock_password", { password });
    if (!ok) {
      errEl.textContent = "Senha incorreta. Tente novamente.";
      pwd.value = "";
      pwd.focus();
    }
  } catch (e) {
    const wait = /^throttled:(\d+)$/.exec(String(e));
    errEl.textContent = wait
      ? t("Muitas tentativas. Tente de novo em {0}s.", [wait[1]])
      : t("Não foi possível desbloquear. Tente novamente.");
  } finally {
    busy = false;
    document.getElementById("unlock").disabled = false;
    document.getElementById("biometric").disabled = false;
  }
}

async function tryBiometric() {
  if (busy || bioUnavailable) return;
  busy = true;
  document.getElementById("unlock").disabled = true;
  document.getElementById("biometric").disabled = true;
  errEl.textContent = "";
  try {
    const ok = await invoke("unlock_biometric");
    if (!ok) {
      errEl.textContent = "Não foi possível confirmar a biometria. Digite sua senha.";
      pwd.focus();
    }
  } catch (e) {
    const msg = String(e);
    if (msg.startsWith("biometric_unavailable:")) {
      const label = msg.slice(msg.indexOf(":") + 1) || bioLabel;
      fallBackToPassword(t("A {0} não está mais disponível. Use sua senha.", [label]));
    } else if (msg.startsWith("biometric_failed:")) {
      fallBackToPassword(t("Não foi possível confirmar a biometria. Digite sua senha."));
    } else {
      errEl.textContent = "Não foi possível desbloquear. Tente novamente.";
      pwd.focus();
    }
  } finally {
    busy = false;
    document.getElementById("unlock").disabled = false;
    document.getElementById("biometric").disabled = false;
  }
}

async function init() {
  document.getElementById("unlock").addEventListener("click", tryUnlock);
  pwd.addEventListener("keydown", (e) => { if (e.key === "Enter") tryUnlock(); });

  bio.addEventListener("click", tryBiometric);

  document.getElementById("reset").addEventListener("click", async (e) => {
    e.preventDefault();
    const ok = await Dlg.confirm(
      "Isso desconecta todas as contas deste aplicativo e remove o bloqueio. Você precisará vincular o WhatsApp novamente pelo QR Code. Suas conversas continuam no celular.",
      { title: "Redefinir o whatRust?", okLabel: "Redefinir", danger: true }
    );
    if (!ok) return;
    try {
      await invoke("reset_app_lock", { confirmed: true });
    } catch (err) {
      errEl.textContent = "Não foi possível redefinir o aplicativo. Tente novamente.";
    }
  });

  try {
    const s = await invoke("get_lock_status");
    bioLabel = s.biometric_label || "";
    if (s.biometric_unavailable) {
      fallBackToPassword(t("A {0} não está mais disponível. Use sua senha.", [bioLabel]));
    } else if (s.biometric_enabled) {
      bio.textContent = bioLabel ? t("Usar {0}", [bioLabel]) : t("Usar biometria");
      bio.hidden = false;
      tryBiometric(); // auto-prompt on load
    }
  } catch (_) {
    // status unavailable — password still works
  }
  pwd.focus();
}

window.addEventListener("DOMContentLoaded", init);
