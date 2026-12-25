const invoke = window.__TAURI__.core.invoke;
const LANGS = ["pt-BR", "en", "es", "ar", "id", "tr"];
const BOOLS = ["close_to_tray", "start_minimized", "autostart", "notifications", "notification_sound", "suppress_web_notification_sounds", "hotkey_enabled", "blur_hotkey_enabled", "menu_bar_icon", "menubar_only", "hide_dock_icon", "notify_when_focused", "notify_active_chat", "respect_muted", "quiet_hours", "single_window", "auto_update_check", "auto_update_install", "hide_app_banner", "page_overlays", "sidebar_resize", "show_unread_counts", "show_profile_picker", "auto_extract_zips"];
const ZOOM_DEFAULT = 1;
const SINGLE_WINDOW_SUBTITLE = "Uma janela com um seletor de contas; as contas ocultas continuam conectadas. Requer reiniciar o whatRust.";

// The menu-bar rows are macOS-only. get_settings reports the OS this build targets
// in `platform`; the rows start hidden and appear here once it is known.
function setMacRows(visible) {
  document.querySelectorAll(".mac-only").forEach((el) => (el.hidden = !visible));
}

// The "Show menu bar icon" subtitle as authored in the markup; kept so it can
// be restored when menu-bar-only is turned back off.
const MENU_ICON_SUBTITLE = "Quando desativado, clique no ícone do Dock para abrir o whatRust";

// In menu-bar-only mode the tray icon is the app's only entry point and the
// backend keeps it visible, so the switch is locked on.
let menuBarIconChecked = true;

function syncMenuBarIconRow() {
  const only = document.getElementById("menubar_only").checked || document.getElementById("hide_dock_icon").checked;
  const icon = document.getElementById("menu_bar_icon");
  icon.disabled = only;
  icon.checked = only ? true : menuBarIconChecked;
  document.getElementById("menu_bar_icon_subtitle").textContent = only
    ? "O ícone da bandeja é o único ponto de entrada no modo somente barra de menus, por isso permanece visível"
    : MENU_ICON_SUBTITLE;
}

// settings.json holds a zoom factor, not a preset name, and the zoom shortcuts
// (Ctrl +/-/wheel) land on levels the four presets do not offer. Show an exact
// match when there is one; otherwise add a temporary "NN%" option so the control
// reflects the real value instead of pretending it is the nearest preset.
function selectNearestZoom(value) {
  const sel = document.getElementById("zoom");
  for (const o of [...sel.options]) if (o.dataset.custom) o.remove();
  const exact = [...sel.options].find((o) => Math.abs(parseFloat(o.value) - value) < 0.005);
  if (exact) {
    sel.value = exact.value;
    return;
  }
  const opt = document.createElement("option");
  opt.dataset.custom = "1";
  opt.value = String(value);
  opt.textContent = Math.round(value * 100) + "%";
  const after = [...sel.options].find((o) => parseFloat(o.value) > value);
  sel.insertBefore(opt, after || null);
  sel.value = opt.value;
}

// The chosen download folder (null = the system Downloads folder). Kept here
// because save() rebuilds the whole settings object from the page.
let downloadDir = null;

function showDownloadDir() {
  const sub = document.getElementById("download_dir_subtitle");
  sub.textContent = downloadDir || "Pasta Downloads do sistema";
  sub.title = downloadDir || "";
  document.getElementById("reset_download_dir").disabled = !downloadDir;
}

// The chosen notification sound file (null = Windows' own sound). Windows only.
let notificationSoundFile = null;

function showNotificationSound() {
  const sub = document.getElementById("notification_sound_file_subtitle");
  // The file's name: the whole path is in the tooltip.
  sub.textContent = notificationSoundFile ? notificationSoundFile.split(/[\\/]/).pop() : "Som padrão do Windows";
  sub.title = notificationSoundFile || "";
  document.getElementById("reset_notification_sound").disabled = !notificationSoundFile;
}

const VOLUMES = ["notification_volume", "call_volume"];

function showVolumes() {
  document.getElementById("notification_volume").disabled = !document.getElementById("notification_sound").checked;
  for (const id of VOLUMES) {
    document.getElementById(id + "_value").textContent = document.getElementById(id).value + "%";
  }
}

async function chooseNotificationSound() {
  try {
    const file = await invoke("pick_notification_sound");
    if (!file) return;
    const previous = notificationSoundFile;
    notificationSoundFile = file;
    showNotificationSound();
    if (!(await save())) {
      notificationSoundFile = previous;
      showNotificationSound();
    }
  } catch (e) { flash(String(e)); }
}

async function resetNotificationSound() {
  notificationSoundFile = null;
  showNotificationSound();
  await save();
}

function showIcon(custom) {
  document.getElementById("icon_subtitle").textContent = custom ? "Personalizado" : "Padrão";
  document.getElementById("reset_icon").disabled = !custom;
}

function flash(message, ms = 4000) {
  const note = document.getElementById("note");
  note.textContent = message;
  setTimeout(() => { if (note.textContent === message) note.textContent = ""; }, ms);
}

async function chooseDownloadDir() {
  try {
    const dir = await invoke("pick_download_dir");
    if (!dir) return;
    const previous = downloadDir;
    downloadDir = dir;
    showDownloadDir();
    // save() shows a refusal in the note; then go back to what is stored.
    if (!(await save())) {
      downloadDir = previous;
      showDownloadDir();
    }
  } catch (e) { flash(String(e)); }
}

async function resetDownloadDir() {
  downloadDir = null;
  showDownloadDir();
  await save();
}

async function chooseIcon() {
  try {
    if (await invoke("choose_app_icon")) { showIcon(true); flash("Alterações salvas ✓", 1500); }
  } catch (e) { flash(String(e), 6000); }
}

async function resetIcon() {
  try {
    await invoke("reset_app_icon");
    showIcon(false);
    flash("Alterações salvas ✓", 1500);
  } catch (e) { flash(String(e), 6000); }
}

function syncQuietRow() {
  document.getElementById("quiet_times_row").hidden = !document.getElementById("quiet_hours").checked;
}

async function exportBackup() {
  try {
    if (await invoke("export_backup")) flash("Backup salvo ✓", 2500);
  } catch (e) { flash(String(e), 6000); }
}

async function importBackup() {
  try {
    const result = await invoke("import_backup");
    if (result === null || result === undefined) return;
    await load();
    const added = result.added || 0;
    if (result.warnings && result.warnings.length) {
      await Dlg.alert(result.warnings.join("\n\n"), { title: t("Backup restaurado ✓") });
    }
    if (added > 0 && await Dlg.confirm(t("Backup restaurado. {0} conta(s) nova(s) abrem após reiniciar e pedem o QR code.", [added]), { title: "Reiniciar agora?", okLabel: "Reiniciar" })) {
      await invoke("restart_app");
    } else {
      flash("Backup restaurado ✓", 2500);
    }
  } catch (e) { flash(String(e), 6000); }
}

async function load() {
  const s = await invoke("get_settings");
  setMacRows(s.platform === "macos");
  // Extra accounts need WKWebView's isolated data stores (macOS 14+). On older
  // Macs the backend refuses the add, so say why up front and disable the row.
  accountsSupported = s.accounts_supported !== false;
  document.getElementById("macos-note").hidden = accountsSupported;
  document.getElementById("new_account_name").disabled = !accountsSupported;
  document.getElementById("add_account").disabled = !accountsSupported;
  // Title bar (Linux): auto hides it on tiling window managers like Hyprland.
  document.getElementById("theme").value = ["light", "dark"].includes(s.theme) ? s.theme : "system";
  document.getElementById("title_bar_row").hidden = s.platform !== "linux";
  document.getElementById("title_bar").value = ["show", "hide"].includes(s.title_bar) ? s.title_bar : "auto";
  document.getElementById("title_bar_subtitle").textContent = s.tiling_wm
    ? t("Detectado: {0}. No modo automático a barra fica oculta.", [s.tiling_wm])
    : "Gerenciadores de janelas lado a lado, como o Hyprland, não usam barra de título.";
  // Rendering (Linux, issue #87): software rendering for GPUs too old for
  // WebKit's GPU compositor. Read at startup, so changes apply after a restart.
  document.getElementById("rendering_row").hidden = s.platform !== "linux";
  document.getElementById("rendering").value = s.rendering === "software" ? "software" : "auto";
  document.getElementById("rendering_subtitle").textContent = s.legacy_gpu
    ? t("Placa de vídeo antiga detectada: o modo automático já renderiza sem GPU.")
    : "Use o modo compatível se a janela ficar em branco em placas de vídeo antigas. Vale ao reiniciar o whatRust.";
  if (/Win/.test(navigator.platform || navigator.userAgent)) {
    const startupRow = document.getElementById("start_minimized").closest("label");
    startupRow.querySelector(".row-title").textContent = "Iniciar minimizado com o Windows";
    startupRow.querySelector(".row-subtitle").textContent = "Vale apenas ao entrar no Windows. Ao abrir pelo atalho, a janela sempre aparece.";
  }
  for (const f of BOOLS) {
    const el = document.getElementById(f);
    if (el) el.checked = !!s[f];
  }
  const sleep = document.getElementById("sleep_idle_hours");
  sleep.value = String(s.sleep_idle_hours || 0);
  if (sleep.value === "") sleep.value = "0";
  document.getElementById("quiet_start").value = s.quiet_start || "22:00";
  document.getElementById("quiet_end").value = s.quiet_end || "08:00";
  syncQuietRow();
  // Menu-bar-only needs WKWebView's inactive-scheduling policy (macOS 14+).
  // Below that the backend ignores the setting, so don't offer the switch.
  const menubarOnly = document.getElementById("menubar_only");
  menubarOnly.disabled = !s.menubar_supported;
  if (s.platform === "macos" && !s.menubar_supported) {
    menubarOnly.checked = false;
    document.getElementById("menubar_only_subtitle").textContent =
      "Requer macOS 14 (Sonoma) ou superior — este Mac não consegue manter um painel oculto conectado";
  }
  // Single-window mode (Linux/macOS): applies after a restart; menu-bar-only wins.
  const swRow = document.getElementById("single_window_row");
  swRow.hidden = !s.single_window_supported;
  const swNote = document.getElementById("single_window_subtitle");
  if (s.single_window_supported && !!s.single_window !== !!s.single_window_active) {
    swNote.textContent = s.single_window && s.menubar_only
      ? "Reinicie o whatRust para aplicar. O modo somente barra de menus tem prioridade sobre esta opção."
      : "Reinicie o whatRust para aplicar a mudança.";
  } else {
    swNote.textContent = SINGLE_WINDOW_SUBTITLE;
  }
  document.getElementById("hotkey").value = window.HotkeyFmt.toDisplay(s.hotkey || "CmdOrCtrl+Shift+W");
  document.getElementById("blur_hotkey").value = window.HotkeyFmt.toDisplay(s.blur_hotkey || "CmdOrCtrl+Shift+B");
  selectNearestZoom(Number.isFinite(s.zoom) ? s.zoom : ZOOM_DEFAULT);
  const lang = LANGS.includes(s.language) ? s.language : "en";
  document.getElementById("language").value = lang;
  if (I18n.lang() !== lang) I18n.setLang(lang);
  menuBarIconChecked = document.getElementById("menu_bar_icon").checked;
  syncMenuBarIconRow();
  downloadDir = s.download_dir || null;
  showDownloadDir();
  document.getElementById("notification_sound_file_row").hidden = s.platform !== "windows";
  notificationSoundFile = s.notification_sound_file || null;
  showNotificationSound();
  for (const id of VOLUMES) document.getElementById(id).value = s[id] ?? 100;
  showVolumes();
  showIcon(!!s.custom_icon);
  loadProxy(s);
}

// --- Proxy (issue #52) ---
let proxyInUse = "";
let proxySupported = true;
let proxySaved = { proxy_mode: "off", proxy_host: "", proxy_port: 0 };

function proxyUrl(mode, host, port) {
  if (mode === "off") return "";
  const h = host.includes(":") && !host.startsWith("[") ? "[" + host + "]" : host;
  return mode + "://" + h.toLowerCase() + ":" + port;
}

function syncProxyRows() {
  const off = document.getElementById("proxy_mode").value === "off";
  document.querySelectorAll(".proxy-field").forEach((el) => (el.hidden = off));
}

// The restart hint shows while the saved proxy differs from the one the open
// webviews were created with.
function syncProxyRestart() {
  const saved = proxyUrl(proxySaved.proxy_mode, proxySaved.proxy_host || "", proxySaved.proxy_port || 0);
  const running = proxyInUse.replace(/\/$/, "");
  document.getElementById("proxy_restart").hidden = saved.replace(/\/$/, "") === running;
}

function loadProxy(s) {
  proxyInUse = s.proxy_in_use || "";
  proxySupported = s.proxy_supported !== false;
  proxySaved = { proxy_mode: s.proxy_mode || "off", proxy_host: s.proxy_host || "", proxy_port: s.proxy_port || 0 };
  const mode = document.getElementById("proxy_mode");
  mode.value = proxySaved.proxy_mode;
  if (!proxySupported) {
    mode.disabled = true;
    mode.value = "off";
  }
  document.getElementById("proxy_host").value = proxySaved.proxy_host;
  document.getElementById("proxy_port").value = proxySaved.proxy_port ? String(proxySaved.proxy_port) : "";
  syncProxyRows();
  syncProxyRestart();
}

async function save() {
  const s = await invoke("get_settings");
  for (const f of BOOLS) {
    const el = document.getElementById(f);
    if (el) s[f] = el.checked;
  }
  const hk = window.HotkeyFmt.fromDisplay(document.getElementById("hotkey").value.trim());
  s.hotkey = hk || "CmdOrCtrl+Shift+W";
  s.blur_hotkey = window.HotkeyFmt.fromDisplay(document.getElementById("blur_hotkey").value.trim()) || "CmdOrCtrl+Shift+B";
  s.zoom = parseFloat(document.getElementById("zoom").value) || ZOOM_DEFAULT;
  s.theme = document.getElementById("theme").value || "system";
  s.title_bar = document.getElementById("title_bar").value || "auto";
  s.rendering = document.getElementById("rendering").value || "auto";
  s.language = document.getElementById("language").value;
  s.download_dir = downloadDir;
  s.notification_sound_file = notificationSoundFile;
  for (const id of VOLUMES) s[id] = Number(document.getElementById(id).value);
  s.sleep_idle_hours = parseInt(document.getElementById("sleep_idle_hours").value, 10) || 0;
  s.quiet_start = document.getElementById("quiet_start").value || "22:00";
  s.quiet_end = document.getElementById("quiet_end").value || "08:00";
  if (proxySupported) {
    s.proxy_mode = document.getElementById("proxy_mode").value;
    s.proxy_host = document.getElementById("proxy_host").value.trim();
    const port = document.getElementById("proxy_port").value.trim();
    // Anything but plain digits becomes 0, which the backend rejects.
    s.proxy_port = /^[0-9]{1,5}$/.test(port) ? parseInt(port, 10) : 0;
  }
  const note = document.getElementById("note");
  try {
    const warn = await invoke("set_settings", { settings: s });
    const saved = await invoke("get_settings");
    proxySaved = { proxy_mode: saved.proxy_mode, proxy_host: saved.proxy_host, proxy_port: saved.proxy_port };
    document.getElementById("proxy_host").value = saved.proxy_host;
    syncProxyRestart();
    if (warn) {
      note.textContent = t("Salvo com observação: {0}", [warn]);
      setTimeout(() => (note.textContent = ""), 6000);
    } else {
      note.textContent = "Alterações salvas ✓";
      setTimeout(() => (note.textContent = ""), 1500);
    }
    window.dispatchEvent(new Event("whatrust:settings-saved"));
    return true;
  } catch (e) {
    note.textContent = String(e);
    return false;
  }
}

// --- Accounts ---
let accountsBusy = false;
let accountsSupported = true;

async function accountAction(action) {
  if (accountsBusy) return;
  accountsBusy = true;
  document.querySelectorAll('#accounts-list button, .add-row input, .add-row button, #startup_account')
    .forEach(el => { el.disabled = true; });
  const note = document.getElementById('accounts-note');
  note.textContent = 'Aguarde…';
  try {
    await action();
    note.textContent = '';
  } catch (error) {
    note.textContent = String(error);
  } finally {
    accountsBusy = false;
    document.getElementById('new_account_name').disabled = !accountsSupported;
    document.getElementById('add_account').disabled = !accountsSupported;
    document.getElementById('startup_account').disabled = false;
    await loadAccounts();
  }
}

function accountMenu(a, accounts, anchor) {
  const previous=document.getElementById("account-actions");if(previous){if(previous.dataset.open==="true")previous.hidePopover();previous.remove();}
  const menu = document.createElement("div"); menu.id="account-actions";menu.className="account-actions";
  const nativePopover=typeof menu.showPopover==="function";
  if(nativePopover)menu.setAttribute("popover", "auto");
  else {menu.style.position="fixed";menu.style.zIndex="9999";menu.showPopover=()=>{menu.style.display="block";menu.dataset.open="true";};menu.hidePopover=()=>{menu.style.display="none";menu.dataset.open="false";anchor.focus({preventScroll:true});};}menu.setAttribute("role", "menu");menu.setAttribute("aria-label", t("Ações de {0}", [a.name]));
  const actions = [
    ["Abrir conta", () => accountAction(() => invoke("open_account", {id:a.id}))],
    ...( /Win/.test(navigator.platform || navigator.userAgent) ? [[a.detached ? "Reintegrar à janela" : "Abrir em janela separada", () => accountAction(() => invoke(a.detached?"attach_account":"detach_account",{id:a.id}))]] : []),
    ["Usar ao iniciar",()=>accountAction(()=>invoke("set_default_account",{id:a.id}))],
    [a.notifications===false?"Ativar notificações desta conta":"Desativar notificações desta conta",()=>accountAction(()=>invoke("set_account_notifications",{id:a.id,on:a.notifications===false}))],
    ["Alterar foto",()=>pickAccountPhoto(a.id)],
    ...(a.photo?[["Remover foto",()=>accountAction(()=>invoke("remove_account_photo",{id:a.id}))]]:[]),
    ["Renomear",async()=>{const name=await Dlg.prompt("",{title:"Renomear conta",value:a.name,okLabel:"Renomear",requiredMessage:"Informe um nome."});if(name!==null&&name!==a.name)await accountAction(()=>invoke("rename_account",{id:a.id,name}));}],
  ];
  const index=accounts.findIndex(x=>x.id===a.id);
  for(const [delta,label] of [[-1,"Mover para cima"],[1,"Mover para baixo"]]) {
    if(index+delta<0||index+delta>=accounts.length)continue;
    actions.push([label,()=>accountAction(()=>{const ids=accounts.map(x=>x.id);[ids[index],ids[index+delta]]=[ids[index+delta],ids[index]];return invoke("reorder_accounts",{ids});})]);
  }
  if(accounts.length>1)actions.push(["Remover conta",async()=>{if(await Dlg.confirm("A sessão local desta conta será apagada. Para usá-la novamente, você precisará ler o QR code.",{title:t('Remover "{0}"?',[a.name]),okLabel:"Remover",danger:true}))await accountAction(()=>invoke("remove_account",{id:a.id}));}]);
  for(const [label,action] of actions){const button=document.createElement("button");button.type="button";button.textContent=label;button.setAttribute("role","menuitem");if(label==="Remover conta")button.className="danger";button.onclick=()=>{menu.hidePopover();menu.dataset.open="false";action();};menu.appendChild(button);}
  const lifecycle=new AbortController();
  const originalHide=menu.hidePopover.bind(menu);
  function afterClose(){menu.dataset.open="false";anchor.setAttribute("aria-expanded","false");lifecycle.abort();if(anchor.isConnected&&!document.querySelector('.dlg-backdrop,.account-actions[data-open="true"]'))anchor.focus({preventScroll:true});}
  menu.hidePopover=()=>{originalHide();afterClose();};
  function place(){
    const r=anchor.getBoundingClientRect(),m=menu.getBoundingClientRect(),padding=12,gap=6;
    const pane=document.querySelector('.prefs').getBoundingClientRect();
    if(!anchor.isConnected||r.bottom<pane.top||r.top>pane.bottom){menu.hidePopover();return;}
    const below=Math.max(0,innerHeight-padding-r.bottom-gap),above=Math.max(0,r.top-gap-padding),natural=menu.scrollHeight+2;
    const down=below>=natural||below>=above;
    menu.style.maxHeight=Math.max(40,Math.min(innerHeight-24,down?below:above))+"px";
    const height=menu.getBoundingClientRect().height;
    const top=down?r.bottom+gap:r.top-height-gap;
    const edge=document.documentElement.dir==="rtl"?r.left:r.right-m.width;
    menu.style.left=Math.max(padding,Math.min(edge,innerWidth-m.width-padding))+"px";
    menu.style.top=Math.max(padding,Math.min(top,innerHeight-height-padding))+"px";
  }
  menu.addEventListener("toggle",e=>{menu.dataset.open=String(e.newState==="open");anchor.setAttribute("aria-expanded",String(e.newState==="open"));if(e.newState==="closed")afterClose();});
  menu.addEventListener("keydown",e=>{
    if(e.key==="Escape"){e.preventDefault();menu.hidePopover();return;}
    const buttons=[...menu.querySelectorAll("button")],at=buttons.indexOf(document.activeElement);
    if(["ArrowDown","ArrowUp","Home","End"].includes(e.key)){e.preventDefault();const next=e.key==="Home"?0:e.key==="End"?buttons.length-1:(at+(e.key==="ArrowDown"?1:-1)+buttons.length)%buttons.length;buttons[next].focus();}
  });
  window.addEventListener("resize",place,{signal:lifecycle.signal});
  document.addEventListener("scroll",place,{capture:true,signal:lifecycle.signal});
  if(!nativePopover)document.addEventListener("pointerdown",e=>{if(!menu.contains(e.target)&&!anchor.contains(e.target))menu.hidePopover();},{signal:lifecycle.signal});
  document.body.appendChild(menu);menu.showPopover();menu.dataset.open="true";anchor.setAttribute("aria-expanded","true");place();menu.querySelector("button").focus();

}
const PHOTO_MAX_BYTES = 5 * 1024 * 1024, PHOTO_SIZE = 96;

// Pick a PNG/JPEG, crop it to a centred square, scale it to 96x96 and hand the
// PNG bytes to the backend (which validates and stores them per account).
function pickAccountPhoto(id) {
  const input = document.createElement("input");
  input.type = "file";
  input.accept = "image/png,image/jpeg";
  input.onchange = async () => {
    const file = input.files && input.files[0];
    if (!file) return;
    const note = document.getElementById("accounts-note");
    if (file.size > PHOTO_MAX_BYTES) { note.textContent = t("A imagem tem mais de 5 MB."); return; }
    await accountAction(async () => {
      let png;
      try {
        const bmp = await createImageBitmap(file);
        const side = Math.min(bmp.width, bmp.height);
        const canvas = document.createElement("canvas");
        canvas.width = canvas.height = PHOTO_SIZE;
        canvas.getContext("2d").drawImage(bmp, (bmp.width - side) / 2, (bmp.height - side) / 2, side, side, 0, 0, PHOTO_SIZE, PHOTO_SIZE);
        const blob = await new Promise((res) => canvas.toBlob(res, "image/png"));
        png = Array.from(new Uint8Array(await blob.arrayBuffer()));
      } catch (e) {
        throw new Error(t("Não foi possível ler a imagem."));
      }
      await invoke("set_account_photo", { id, png });
    });
  };
  input.click();
}

function renderAccounts(accounts) {
  const list=document.getElementById("accounts-list"),startup=document.getElementById("startup_account");
  if(document.getElementById("account-actions")?.dataset.open==="true")return;
  list.replaceChildren();startup.replaceChildren();
  for(const a of accounts){
    const option=document.createElement("option");option.value=a.id;option.textContent=a.name;option.selected=a.is_default;startup.appendChild(option);
    const row=document.createElement("div");row.className="account-row";
    const avatar=document.createElement("span");avatar.className="account-avatar";avatar.setAttribute("aria-hidden","true");if(a.photo){const img=document.createElement("img");img.src=a.photo;img.alt="";avatar.classList.add("has-photo");avatar.appendChild(img);}else avatar.textContent=a.name.trim().split(/\s+/).slice(0,2).map(x=>x[0]).join("").toUpperCase();
    const open=document.createElement("button");open.type="button";open.className="account-open";open.setAttribute("aria-label",t("Abrir {0}",[a.name]));
    const name=document.createElement("span");name.className="acct-name";name.textContent=a.name;
    const info=document.createElement("span");info.className="acct-subtitle";info.textContent=a.detached?"Em janela separada":a.is_default?"Conta ao iniciar":"WhatsApp";open.append(name,info);open.onclick=()=>accountAction(()=>invoke("open_account",{id:a.id}));
    row.append(avatar,open);
    if(a.unread){const badge=document.createElement("span");badge.className="acct-unread";badge.textContent=a.unread;badge.title=t("{0} conversas não lidas",[a.unread]);row.appendChild(badge);}
    if(a.notifications===false){const off=document.createElement("span");off.className="acct-muted";off.textContent="🔕";off.title=t("Notificações desativadas para esta conta");off.setAttribute("role","img");off.setAttribute("aria-label",off.title);row.appendChild(off);}
    const more=document.createElement("button");more.type="button";more.className="account-more";more.textContent="⋮";more.setAttribute("aria-label",t("Opções de {0}",[a.name]));more.setAttribute("aria-haspopup","menu");more.onclick=()=>accountMenu(a,accounts,more);row.appendChild(more);list.appendChild(row);
  }
}

async function loadAccounts() {
  try {
    const accounts = await invoke("list_accounts");
    renderAccounts(accounts);
  } catch (e) {
    document.getElementById('accounts-note').textContent = t('Não foi possível carregar as contas: {0}', [String(e)]);
  }
}

// Code contributors, credited on the About page. Links open in the browser
// through the backend, which builds the github.com address itself.
const CONTRIBUTORS = ["karem505", "matheuscardosoj", "janbridley", "maerlin", "LILQK", "vrieza", "t43riz"];
function renderContributors() {
  const list = document.getElementById("contributors");
  if (!list) return;
  for (const login of CONTRIBUTORS) {
    const li = document.createElement("li");
    const a = document.createElement("a");
    a.href = "https://github.com/" + login;
    a.textContent = login;
    a.addEventListener("click", (e) => {
      e.preventDefault();
      invoke("open_contributor", { login }).catch(() => {});
    });
    li.appendChild(a);
    list.appendChild(li);
  }
}

async function addAccount() {
  const input = document.getElementById("new_account_name");
  const name = input.value.trim();
  if (!name || accountsBusy) return;
  await accountAction(async () => {
    await invoke("add_account", { name });
    input.value = "";
  });
}

// --- Problems (GitHub issues) ---
// Loaded strictly on demand: nothing is fetched on startup or tab navigation.
// Leaving the Problems section clears the rendered list, detail view, and every
// in-memory cache so issues and comment threads do not linger in RAM.

const ISSUE_CACHE_MS = 120000;
const RATE_LIMIT_PREFIX = "rate-limit:";
const issueCache = { open: null, closed: null };
const issueCacheAt = { open: 0, closed: 0 };
const issueSyncAt = { open: "", closed: "" };
const issueDetailCache = new Map();
// Issues created from this window, with their local creation time. They stay
// visible even if a refresh fetches a CDN snapshot published before the
// workflow caught up with the new issue.
const optimisticIssues = new Map();
let currentIssueState = "open";
let currentIssueNumber = null;
let issueRequest = 0;
let issueDetailRequest = 0;
let loadingIssueState = null;

function cachedIssueList(state) {
  if (!issueCache[state]) return null;
  if (Date.now() - (issueCacheAt[state] || 0) > ISSUE_CACHE_MS) return null;
  return issueCache[state];
}

function mergeOptimisticIssues(items, state, syncedAt) {
  if (state !== "open") return items;
  const snapshotMs = syncedAt ? Date.parse(syncedAt) : NaN;
  let merged = items.slice();
  for (const [number, entry] of Array.from(optimisticIssues.entries())) {
    if (merged.some((i) => i.number === number)) {
      optimisticIssues.delete(number);
      continue;
    }
    if (Number.isFinite(snapshotMs) && snapshotMs >= entry.at) {
      optimisticIssues.delete(number);
      continue;
    }
    merged = [entry.issue, ...merged];
  }
  return merged;
}

function resetIssueCache() {
  issueCache.open = null;
  issueCache.closed = null;
  issueCacheAt.open = 0;
  issueCacheAt.closed = 0;
  issueSyncAt.open = "";
  issueSyncAt.closed = "";
}

// The workflow's snapshot timestamp is shown under the tabs when the CDN copy
// was used; the direct GitHub fallback has no snapshot time to show.
function renderIssueSync() {
  const el = document.getElementById("issues_sync");
  if (!el) return;
  const when = issueDate(issueSyncAt[currentIssueState]);
  el.textContent = when ? t("Sincronizado em {0}", [when]) : "";
}

function clearIssues() {
  issueRequest++;
  issueDetailRequest++;
  resetIssueCache();
  issueDetailCache.clear();
  optimisticIssues.clear();
  currentIssueState = "open";
  currentIssueNumber = null;
  loadingIssueState = null;
  for (const [name, button] of [["open", "issues_tab_open"], ["closed", "issues_tab_closed"]]) {
    const el = document.getElementById(button);
    if (el) el.setAttribute("aria-selected", String(name === "open"));
  }
  const filter = document.getElementById("issues_filter");
  if (filter) filter.value = "";
  for (const id of ["issues_list", "issue_detail_comments", "issue_detail_body", "issue_detail_labels",
    "issue_detail_meta", "issue_detail_title"]) {
    const el = document.getElementById(id);
    if (el) el.replaceChildren();
  }
  const detailLabels = document.getElementById("issue_detail_labels");
  if (detailLabels) detailLabels.hidden = true;
  for (const id of ["issues_note", "issues_sync", "issue_detail_note"]) {
    const el = document.getElementById(id);
    if (el) el.textContent = "";
  }
  const list = document.getElementById("issues_list");
  if (list) list.hidden = true;
  for (const id of ["issues_tabs", "issues_filter", "issues_note", "issues_sync"]) {
    const el = document.getElementById(id);
    if (el) el.hidden = false;
  }
  const detail = document.getElementById("issue_detail");
  if (detail) detail.hidden = true;
  const commentsTitle = document.getElementById("issue_detail_comments_title");
  if (commentsTitle) commentsTitle.hidden = true;
  const form = document.getElementById("issues_form");
  if (form) form.hidden = true;
  for (const id of ["issue_title", "issue_body", "issue_labels"]) {
    const field = document.getElementById(id);
    if (field) field.value = "";
  }
  invoke("clear_issues_cache").catch(() => {});
}
window.__whatrustClearIssues = clearIssues;

function issueDate(iso) {
  const d = new Date(iso);
  if (Number.isNaN(d.getTime())) return "";
  try {
    return new Intl.DateTimeFormat(I18n.locale(), { dateStyle: "medium" }).format(d);
  } catch (e) {
    return d.toLocaleDateString();
  }
}

function issueMatches(issue, query) {
  const q = query.trim().toLowerCase();
  if (!q) return true;
  const labels = (issue.labels || []).map((l) => l.name);
  return [`#${issue.number}`, issue.title, issue.author, ...labels]
    .some((v) => String(v || "").toLowerCase().includes(q));
}

function issueStateLabel(state) {
  return state === "closed" ? t("Fechada") : t("Aberta");
}

// The Rust side reports an exhausted GitHub quota as "rate-limit:<reset>".
// Show a localized countdown and a way to keep reading issues on github.com.
function rateLimitReset(error) {
  const raw = String(error);
  if (!raw.startsWith(RATE_LIMIT_PREFIX)) return null;
  const reset = Number(raw.slice(RATE_LIMIT_PREFIX.length));
  return Number.isFinite(reset) && reset > 0 ? reset : 0;
}

function renderRateLimit(note, reset) {
  note.replaceChildren();
  const minutes = reset ? Math.max(1, Math.ceil((reset - Date.now() / 1000) / 60)) : 0;
  const text = minutes
    ? t("Limite de requisições do GitHub atingido. Tente novamente em {0} minutos ou abra as issues diretamente no GitHub.", [minutes])
    : t("Limite de requisições do GitHub atingido. Tente novamente mais tarde ou abra as issues diretamente no GitHub.");
  note.appendChild(document.createTextNode(text + " "));
  const link = document.createElement("a");
  link.href = "https://github.com/karem505/whatRust/issues";
  link.textContent = t("Ver issues no GitHub");
  link.addEventListener("click", (e) => {
    e.preventDefault();
    invoke("open_issues_page").catch((err) => flash(String(err)));
  });
  note.appendChild(link);
}

function renderIssueError(note, error, label) {
  const reset = rateLimitReset(error);
  if (reset !== null) {
    renderRateLimit(note, reset);
  } else {
    note.textContent = t(label, [String(error)]);
  }
}

// GitHub bodies are untrusted Markdown. Build real DOM nodes (never innerHTML)
// so a `<script>` or an `onerror=` in a report is shown as text, and only
// http(s) links are turned into text; nothing can run from the page.
const inlineMarkdown = /`([^`]+)`|\*\*([^*]+)\*\*|\[([^\]]+)\]\((https?:\/\/[^\s)]+)\)/g;

function appendInline(parent, text) {
  const source = String(text || "");
  let last = 0;
  for (const match of source.matchAll(inlineMarkdown)) {
    if (match.index > last) {
      parent.appendChild(document.createTextNode(source.slice(last, match.index)));
    }
    if (match[1] !== undefined) {
      const code = document.createElement("code");
      code.textContent = match[1];
      parent.appendChild(code);
    } else if (match[2] !== undefined) {
      const strong = document.createElement("strong");
      strong.textContent = match[2];
      parent.appendChild(strong);
    } else {
      const link = document.createElement("span");
      link.className = "issue-link";
      link.textContent = `${match[3]} (${match[4]})`;
      parent.appendChild(link);
    }
    last = match.index + match[0].length;
  }
  if (last < source.length) {
    parent.appendChild(document.createTextNode(source.slice(last)));
  }
}

function markdownBlockStart(line) {
  return /^\s*```/.test(line) || /^\s*(#{1,6})\s+/.test(line)
    || /^\s*[-*+]\s+/.test(line) || /^\s*\d+[.)]\s+/.test(line)
    || /^\s*>\s?/.test(line);
}

function renderMarkdown(container, source) {
  container.replaceChildren();
  const lines = String(source || "").replace(/\r\n?/g, "\n").split("\n");
  let i = 0;
  while (i < lines.length) {
    const line = lines[i];
    if (!line.trim()) { i++; continue; }
    if (/^\s*```/.test(line)) {
      i++;
      const code = [];
      while (i < lines.length && !/^\s*```/.test(lines[i])) code.push(lines[i++]);
      if (i < lines.length) i++;
      const pre = document.createElement("pre");
      const block = document.createElement("code");
      block.textContent = code.join("\n");
      pre.appendChild(block);
      container.appendChild(pre);
      continue;
    }
    const heading = line.match(/^\s*(#{1,6})\s+(.*)$/);
    if (heading) {
      const level = Math.min(6, heading[1].length + 1);
      const title = document.createElement(`h${level}`);
      title.className = "issue-heading";
      appendInline(title, heading[2]);
      container.appendChild(title);
      i++;
      continue;
    }
    if (/^\s*>\s?/.test(line)) {
      const quote = document.createElement("blockquote");
      const paragraph = document.createElement("p");
      const quoted = [];
      while (i < lines.length) {
        const match = lines[i].match(/^\s*>\s?(.*)$/);
        if (!match) break;
        quoted.push(match[1]);
        i++;
      }
      appendInline(paragraph, quoted.join("\n"));
      quote.appendChild(paragraph);
      container.appendChild(quote);
      continue;
    }
    if (/^\s*[-*+]\s+/.test(line)) {
      const list = document.createElement("ul");
      while (i < lines.length) {
        const match = lines[i].match(/^\s*[-*+]\s+(.*)$/);
        if (!match) break;
        const item = document.createElement("li");
        appendInline(item, match[1]);
        list.appendChild(item);
        i++;
      }
      container.appendChild(list);
      continue;
    }
    if (/^\s*\d+[.)]\s+/.test(line)) {
      const list = document.createElement("ol");
      while (i < lines.length) {
        const match = lines[i].match(/^\s*\d+[.)]\s+(.*)$/);
        if (!match) break;
        const item = document.createElement("li");
        appendInline(item, match[1]);
        list.appendChild(item);
        i++;
      }
      container.appendChild(list);
      continue;
    }
    const paragraph = [];
    while (i < lines.length && lines[i].trim() && !markdownBlockStart(lines[i])) {
      paragraph.push(lines[i++]);
    }
    const text = document.createElement("p");
    appendInline(text, paragraph.join("\n"));
    container.appendChild(text);
    if (!paragraph.length) i++;
  }
}

function issueLabels(container, items) {
  container.replaceChildren();
  container.hidden = !items || !items.length;
  for (const item of items || []) {
    const tag = document.createElement("span");
    tag.className = "issue-label";
    tag.textContent = item.name;
    if (/^[0-9a-f]{6}$/i.test(item.color || "")) {
      tag.style.borderColor = `#${item.color}`;
      tag.style.backgroundColor = `#${item.color}22`;
    }
    container.appendChild(tag);
  }
}

function renderIssues(error) {
  const list = document.getElementById("issues_list");
  const note = document.getElementById("issues_note");
  if (!list || !note) return;
  list.replaceChildren();
  list.hidden = true;
  if (error) {
    renderIssueError(note, error, "Não foi possível carregar as issues: {0}");
    return;
  }
  const items = issueCache[currentIssueState];
  if (items === null) {
    note.textContent = loadingIssueState === currentIssueState ? t("Carregando issues…") : "";
    return;
  }
  list.hidden = false;
  const shown = items.filter((issue) =>
    issueMatches(issue, document.getElementById("issues_filter").value));
  note.textContent = shown.length ? "" : t("Nenhuma issue encontrada.");
  for (const issue of shown) {
    const li = document.createElement("li");
    li.className = "issue";
    const link = document.createElement("a");
    link.href = issue.url || `https://github.com/karem505/whatRust/issues/${issue.number}`;
    link.textContent = `#${issue.number} ${issue.title}`;
    link.addEventListener("click", (e) => {
      e.preventDefault();
      openIssueDetail(issue.number);
    });
    li.appendChild(link);

    const meta = document.createElement("span");
    meta.className = "issue-meta";
    const parts = [];
    if (issue.author) parts.push(t("por {0}", [issue.author]));
    const when = issueDate(issue.created_at);
    if (when) parts.push(when);
    parts.push(t("{0} comentários", [issue.comments]));
    meta.textContent = parts.join(" · ");
    li.appendChild(meta);

    if (issue.labels && issue.labels.length) {
      const labels = document.createElement("span");
      labels.className = "issue-labels";
      issueLabels(labels, issue.labels);
      li.appendChild(labels);
    }
    list.appendChild(li);
  }
}

function showIssueList() {
  currentIssueNumber = null;
  issueDetailRequest++;
  document.getElementById("issue_detail").hidden = true;
  for (const id of ["issues_tabs", "issues_filter", "issues_note", "issues_sync", "issues_list"]) {
    document.getElementById(id).hidden = false;
  }
}

function showIssueDetail() {
  document.getElementById("issue_detail").hidden = false;
  for (const id of ["issues_tabs", "issues_filter", "issues_note", "issues_sync", "issues_list", "issues_form"]) {
    document.getElementById(id).hidden = true;
  }
}

function renderIssueDetail(detail) {
  document.getElementById("issue_detail_title").textContent =
    `#${detail.number} ${detail.title}`;

  const meta = document.getElementById("issue_detail_meta");
  meta.replaceChildren();
  const state = document.createElement("span");
  state.className = `issue-state issue-state-${detail.state === "closed" ? "closed" : "open"}`;
  state.textContent = issueStateLabel(detail.state);
  meta.appendChild(state);
  const parts = [];
  if (detail.author) parts.push(t("por {0}", [detail.author]));
  const when = issueDate(detail.created_at);
  if (when) parts.push(when);
  const count = Array.isArray(detail.comments) ? detail.comments.length : 0;
  parts.push(t("{0} comentários", [count]));
  if (parts.length) meta.appendChild(document.createTextNode(parts.join(" · ")));

  issueLabels(document.getElementById("issue_detail_labels"), detail.labels || []);

  const body = document.getElementById("issue_detail_body");
  if (detail.body && detail.body.trim()) {
    renderMarkdown(body, detail.body);
  } else {
    body.replaceChildren();
    const empty = document.createElement("p");
    empty.className = "group-note";
    empty.textContent = t("Nenhuma descrição fornecida.");
    body.appendChild(empty);
  }

  const title = document.getElementById("issue_detail_comments_title");
  title.hidden = false;
  const list = document.getElementById("issue_detail_comments");
  list.replaceChildren();
  const comments = Array.isArray(detail.comments) ? detail.comments : [];
  if (!comments.length) {
    const empty = document.createElement("li");
    empty.className = "issue-comment issue-comment-empty";
    empty.textContent = t("Nenhum comentário ainda.");
    list.appendChild(empty);
    return;
  }
  for (const comment of comments) {
    const item = document.createElement("li");
    item.className = "issue-comment";
    const head = document.createElement("div");
    head.className = "issue-comment-head";
    const author = document.createElement("strong");
    author.textContent = comment.author || "";
    head.appendChild(author);
    const date = issueDate(comment.created_at);
    if (date) {
      const stamp = document.createElement("span");
      stamp.className = "issue-comment-date";
      stamp.textContent = date;
      head.appendChild(stamp);
    }
    item.appendChild(head);
    const text = document.createElement("div");
    text.className = "issue-comment-body";
    renderMarkdown(text, comment.body || "");
    item.appendChild(text);
    list.appendChild(item);
  }
}

async function openIssueDetail(number, force) {
  if (!number) return;
  currentIssueNumber = number;
  showIssueDetail();
  const note = document.getElementById("issue_detail_note");
  note.textContent = "";
  document.getElementById("issue_detail_title").textContent = `#${number}`;
  document.getElementById("issue_detail_meta").replaceChildren();
  document.getElementById("issue_detail_labels").replaceChildren();
  document.getElementById("issue_detail_body").replaceChildren();
  document.getElementById("issue_detail_comments").replaceChildren();
  document.getElementById("issue_detail_comments_title").hidden = true;

  if (!force && issueDetailCache.has(number)) {
    renderIssueDetail(issueDetailCache.get(number));
    return;
  }
  const request = ++issueDetailRequest;
  note.textContent = t("Carregando issue…");
  try {
    const detail = await invoke("get_issue_details", { number });
    if (request !== issueDetailRequest || currentIssueNumber !== number) return;
    issueDetailCache.set(number, detail);
    note.textContent = "";
    renderIssueDetail(detail);
  } catch (e) {
    if (request !== issueDetailRequest || currentIssueNumber !== number) return;
    renderIssueError(note, e, "Não foi possível carregar a issue: {0}");
  }
}

function refreshIssues() {
  issueDetailCache.clear();
  resetIssueCache();
  // Reload the list even while a detail is open, so going back shows the same
  // fresh snapshot instead of the old one.
  loadIssues(true);
  if (currentIssueNumber !== null) {
    openIssueDetail(currentIssueNumber, true);
  }
}

async function loadIssues(refresh) {
  const state = currentIssueState;
  const request = ++issueRequest;
  if (refresh) {
    resetIssueCache();
  }
  issueCache[state] = null;
  issueSyncAt[state] = "";
  loadingIssueState = state;
  renderIssueSync();
  renderIssues();
  try {
    const result = await invoke("get_issues", { state, refresh: Boolean(refresh) });
    if (request !== issueRequest) return;
    loadingIssueState = null;
    const rawItems = Array.isArray(result) ? result : (result && result.items) || [];
    const items = mergeOptimisticIssues(rawItems, state, result && result.synced_at);
    issueCache[state] = items;
    issueCacheAt[state] = Date.now();
    issueSyncAt[state] = result && result.synced_at ? result.synced_at : "";
    renderIssueSync();
    renderIssues();
  } catch (e) {
    if (request !== issueRequest) return;
    loadingIssueState = null;
    issueCache[state] = [];
    issueCacheAt[state] = 0;
    issueSyncAt[state] = "";
    renderIssueSync();
    renderIssues(e);
  }
}

function setIssuesTab(state) {
  if (state === currentIssueState) return;
  currentIssueState = state;
  for (const [name, button] of [["open", "issues_tab_open"], ["closed", "issues_tab_closed"]]) {
    document.getElementById(button).setAttribute("aria-selected", String(name === state));
  }
  document.getElementById("issues_filter").value = "";
  renderIssueSync();
  renderIssues();
}

window.addEventListener("DOMContentLoaded", () => {
  // The macOS rows stay hidden until load() knows the platform.
  document.getElementById("menubar_only").addEventListener("change", syncMenuBarIconRow);
  document.getElementById("hide_dock_icon").addEventListener("change", syncMenuBarIconRow);
  load();
  loadAccounts();
  loadLock();
  wireLock();
  document.getElementById("save").addEventListener("click", save);
  document.getElementById("relaunch").addEventListener("click", async () => {
    try { await invoke("restart_app"); } catch (e) { flash(String(e), 6000); }
  });
  // The update switches apply at once, like zoom and language.
  for (const id of ["auto_update_check", "auto_update_install"]) {
    document.getElementById(id).addEventListener("change", save);
  }
  document.getElementById("proxy_mode").addEventListener("change", syncProxyRows);
  document.getElementById("proxy_restart_btn").addEventListener("click", async () => {
    try {
      await invoke("restart_app");
    } catch (e) {
      document.getElementById("note").textContent = String(e);
    }
  });
  document.getElementById("add_account").addEventListener("click", addAccount);
  renderContributors();
  document.getElementById("issues_refresh").addEventListener("click", refreshIssues);
  document.getElementById("issues_tab_open").addEventListener("click", () => setIssuesTab("open"));
  document.getElementById("issues_tab_closed").addEventListener("click", () => setIssuesTab("closed"));
  document.getElementById("issues_filter").addEventListener("input", () => renderIssues());
  document.getElementById("issue_detail_back").addEventListener("click", showIssueList);
  document.getElementById("issue_detail_open").addEventListener("click", () => {
    if (currentIssueNumber !== null) {
      invoke("open_issue", { number: currentIssueNumber }).catch((err) => flash(String(err)));
    }
  });
  document.getElementById("issues_new").addEventListener("click", () => {
    document.getElementById("issues_form").hidden = false;
    document.getElementById("issue_fallback_note").hidden = true;
    document.getElementById("issue_fallback").hidden = true;
    document.getElementById("issue_title").focus();
  });
  document.getElementById("issue_cancel").addEventListener("click", () => {
    document.getElementById("issues_form").hidden = true;
  });
  document.getElementById("issue_fallback").addEventListener("click", async () => {
    try {
      await invoke("open_new_issue", {
        title: document.getElementById("issue_title").value,
        body: document.getElementById("issue_body").value,
        labels: document.getElementById("issue_labels").value,
      });
      flash(t("O GitHub foi aberto. Envie a issue por lá e clique em Atualizar."), 6000);
    } catch (err) {
      flash(String(err), 6000);
    }
  });
  document.getElementById("issues_form").addEventListener("submit", async (e) => {
    e.preventDefault();
    const form = document.getElementById("issues_form");
    const submit = document.getElementById("issue_submit");
    const fallbackNote = document.getElementById("issue_fallback_note");
    const fallbackButton = document.getElementById("issue_fallback");
    const fields = {
      title: document.getElementById("issue_title"),
      body: document.getElementById("issue_body"),
      labels: document.getElementById("issue_labels"),
    };
    fallbackNote.hidden = true;
    fallbackButton.hidden = true;
    submit.disabled = true;
    try {
      const issue = await invoke("create_issue", {
        title: fields.title.value,
        body: fields.body.value,
        labels: fields.labels.value,
      });
      form.hidden = true;
      for (const field of Object.values(fields)) field.value = "";
      optimisticIssues.set(issue.number, { issue, at: Date.now() });
      issueCache.open = Array.isArray(issueCache.open)
        ? [issue, ...issueCache.open.filter((i) => i.number !== issue.number)]
        : [issue];
      issueCacheAt.open = Date.now();
      if (currentIssueState !== "open") setIssuesTab("open");
      else renderIssues();
      flash(t("Issue #{0} enviada.", [issue.number]), 6000);
    } catch {
      // No relay deployed for this build, or it is unreachable: keep the typed
      // text and offer a pre-filled GitHub form instead of losing the draft.
      fallbackNote.hidden = false;
      fallbackButton.hidden = false;
    } finally {
      submit.disabled = false;
    }
  });
  // Problems loads only when Refresh is clicked; leaving its section frees the
  // rendered list, open detail thread, and cached data.
  renderIssueSync();
  renderIssues();
  document.querySelectorAll(".settings-nav a").forEach((link) => {
    link.addEventListener("click", () => {
      if (link.hash !== "#sec-problemas") clearIssues();
    });
  });
  window.addEventListener("hashchange", () => {
    if (location.hash !== "#sec-problemas") clearIssues();
  });
  const backToChat = document.getElementById("back-to-chat");
  if (backToChat) backToChat.addEventListener("click", clearIssues);
  window.addEventListener("pagehide", clearIssues);
  window.addEventListener("beforeunload", clearIssues);
  document.addEventListener("visibilitychange", () => {
    if (document.hidden) clearIssues();
  });
  const problemsSection = document.getElementById("sec-problemas");
  if (problemsSection && typeof MutationObserver !== "undefined") {
    new MutationObserver(() => {
      if (problemsSection.hidden) clearIssues();
    }).observe(problemsSection, { attributes: true, attributeFilter: ["hidden"] });
  }
  document.getElementById('startup_account').addEventListener('change', event => {
    const id = event.target.value;
    accountAction(() => invoke('set_default_account', { id }));
  });
  document.getElementById("new_account_name").addEventListener("keydown", (e) => {
    if (e.key === "Enter") addAccount();
  });
  document.getElementById("record_hotkey").addEventListener("click", () => toggleRecording("hotkey", "record_hotkey"));
  document.getElementById("record_blur_hotkey").addEventListener("click", () => toggleRecording("blur_hotkey", "record_blur_hotkey"));
  document.getElementById("choose_download_dir").addEventListener("click", chooseDownloadDir);
  document.getElementById("reset_download_dir").addEventListener("click", resetDownloadDir);
  document.getElementById("choose_notification_sound").addEventListener("click", chooseNotificationSound);
  document.getElementById("reset_notification_sound").addEventListener("click", resetNotificationSound);
  document.getElementById("notification_sound").addEventListener("change", showVolumes);
  // Like zoom, a volume applies at once: on release, not while dragging.
  for (const id of VOLUMES) {
    document.getElementById(id).addEventListener("input", showVolumes);
    document.getElementById(id).addEventListener("change", save);
  }
  document.getElementById("choose_icon").addEventListener("click", chooseIcon);
  document.getElementById("reset_icon").addEventListener("click", resetIcon);
  // Zoom saves on change rather than on Save: picking a size you cannot see the
  // effect of is guesswork, and the webview applies it immediately.
  document.getElementById("zoom").addEventListener("change", save);
  document.getElementById("theme").addEventListener("change", save);
  document.getElementById("title_bar").addEventListener("change", save);
  document.getElementById("rendering").addEventListener("change", save);
  document.getElementById("quiet_hours").addEventListener("change", syncQuietRow);
  document.getElementById("export_backup").addEventListener("click", exportBackup);
  document.getElementById("import_backup").addEventListener("click", importBackup);
  // The zoom shortcuts change it from the WhatsApp window; catch up on return.
  window.addEventListener("focus", () => {
    invoke("get_settings").then((s) => {
      if (Number.isFinite(s.zoom)) selectNearestZoom(s.zoom);
    }).catch(() => {});
  });
  // Language applies at once, like zoom.
  document.getElementById("language").addEventListener("change", async () => {
    I18n.setLang(document.getElementById("language").value);
    await save();
  });
});

// --- App lock ---

async function loadLock() {
  let s;
  try {
    s = await invoke("get_lock_status");
  } catch (e) {
    return;
  }
  const disabled = document.getElementById("lock-disabled");
  const enabled = document.getElementById("lock-enabled");
  disabled.hidden = s.enabled;
  enabled.hidden = !s.enabled;

  if (s.enabled) {
    const row = document.getElementById("biometric_row");
    row.hidden = !s.biometric_available;
    document.getElementById("biometric_label").textContent = t("Usar {0}", [s.biometric_label]);
    document.getElementById("biometric_enabled").checked = s.biometric_enabled;
    document.getElementById("lock_on_launch").checked = s.lock_on_launch;
    document.getElementById("lock_on_hide").checked = s.lock_on_hide;
    document.getElementById("idle_min").value = String(Math.round(s.idle_secs / 60));
  }
}

async function saveLockOptions() {
  const idleMin = parseInt(document.getElementById("idle_min").value, 10) || 0;
  await invoke("set_app_lock_options", {
    lockOnLaunch: document.getElementById("lock_on_launch").checked,
    lockOnHide: document.getElementById("lock_on_hide").checked,
    idleSecs: Math.max(0, idleMin) * 60,
  });
}

function wireLock() {
  document.getElementById("enable_lock").addEventListener("click", async () => {
    const a = document.getElementById("lock_pw1").value;
    const b = document.getElementById("lock_pw2").value;
    try {
      await invoke("set_app_lock_password", { new: a, confirm: b });
      document.getElementById("lock_pw1").value = "";
      document.getElementById("lock_pw2").value = "";
      await loadLock();
    } catch (e) { await Dlg.alert(String(e), { title: "Não foi possível ativar o bloqueio" }); }
  });

  document.getElementById("lock_now").addEventListener("click", async () => {
    try { await invoke("lock_app"); } catch (e) { await Dlg.alert(String(e), { title: "Não foi possível bloquear" }); }
  });

  document.getElementById("change_pw").addEventListener("click", async () => {
    const current = await Dlg.prompt("", {
      title: "Senha atual",
      password: true,
      okLabel: "Continuar",
      requiredMessage: "Informe sua senha atual.",
    });
    if (current === null) return;
    const next = await Dlg.prompt("Pelo menos 6 caracteres.", {
      title: "Nova senha",
      password: true,
      okLabel: "Alterar",
      requiredMessage: "Informe uma nova senha.",
    });
    if (next === null) return;
    try {
      await invoke("change_app_lock_password", { current, new: next, confirm: next });
      await Dlg.alert("Sua senha de bloqueio foi alterada.", { title: "Senha alterada" });
    } catch (e) { await Dlg.alert(String(e), { title: "Não foi possível alterar a senha" }); }
  });

  document.getElementById("disable_lock").addEventListener("click", async () => {
    const current = await Dlg.prompt("Informe sua senha atual para desativar o bloqueio.", {
      title: "Desativar bloqueio",
      password: true,
      okLabel: "Desativar",
      danger: true,
      requiredMessage: "Informe sua senha atual.",
    });
    if (current === null) return;
    try {
      await invoke("disable_app_lock", { current });
      await loadLock();
    } catch (e) { await Dlg.alert(String(e), { title: "Não foi possível desativar o bloqueio" }); }
  });

  document.getElementById("biometric_enabled").addEventListener("change", async (e) => {
    try {
      await invoke("set_biometric_enabled", { enabled: e.target.checked });
    } catch (err) {
      e.target.checked = !e.target.checked; // revert on failure
      await Dlg.alert(String(err), { title: "Não foi possível alterar a biometria" });
    }
    await loadLock();
  });

  const reportLockOptionFailure = (e) => Dlg.alert(String(e), { title: "Não foi possível salvar" });
  for (const id of ["lock_on_launch", "lock_on_hide"]) {
    document.getElementById(id).addEventListener("change", () => saveLockOptions().catch(reportLockOptionFailure));
  }
  document.getElementById("idle_min").addEventListener("change", () => saveLockOptions().catch(reportLockOptionFailure));
}

// --- Shortcut recorder ---

let recordingHotkey = false;
let hotkeyPrev = "";
let recordInputId = "hotkey";
let recordBtnId = "record_hotkey";
const MODIFIER_KEYS = new Set(["Control", "Shift", "Alt", "Meta"]);

function setHotkeyHint(msg) {
  const hint = document.getElementById("hotkey_hint");
  if (!msg) { hint.hidden = true; hint.textContent = ""; }
  else { hint.textContent = msg; hint.hidden = false; }
}

function stopRecording(restore) {
  if (!recordingHotkey) return;
  recordingHotkey = false;
  window.removeEventListener("keydown", onRecordKeydown, true);
  window.removeEventListener("blur", onRecordBlur, true);
  const btn = document.getElementById(recordBtnId);
  btn.textContent = "Gravar";
  btn.classList.remove("recording");
  if (restore) document.getElementById(recordInputId).value = hotkeyPrev;
}

function onRecordBlur() { setHotkeyHint(""); stopRecording(true); }

function onRecordKeydown(e) {
  e.preventDefault();
  e.stopPropagation();
  if (MODIFIER_KEYS.has(e.key)) return;            // ignore bare modifiers
  if (e.key === "Escape") { setHotkeyHint(""); stopRecording(true); return; }
  const mods = { ctrl: e.ctrlKey, alt: e.altKey, shift: e.shiftKey, meta: e.metaKey };
  const accel = window.HotkeyFmt.comboToAccelerator(mods, e.code);
  if (accel === null) { setHotkeyHint("Tecla não suportada. Tente outra."); return; }
  if (!window.HotkeyFmt.isValidCombo(mods, e.code)) {
    setHotkeyHint("Inclua Ctrl, Alt ou Shift.");
    return;
  }
  document.getElementById(recordInputId).value = window.HotkeyFmt.toDisplay(accel);
  setHotkeyHint("");
  stopRecording(false);
}

function toggleRecording(inputId, btnId) {
  if (recordingHotkey) { setHotkeyHint(""); stopRecording(true); return; }
  recordingHotkey = true;
  recordInputId = inputId;
  recordBtnId = btnId;
  hotkeyPrev = document.getElementById(inputId).value;
  const btn = document.getElementById(btnId);
  btn.textContent = "Pressione as teclas… (Esc cancela)";
  btn.classList.add("recording");
  setHotkeyHint("");
  window.addEventListener("keydown", onRecordKeydown, true);
  window.addEventListener("blur", onRecordBlur, true);
}
