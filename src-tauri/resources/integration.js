(function () {
  "use strict";
  function L(pt, en, tr) { return window.__WR_LANG === "tr" && tr !== undefined ? tr : window.__WR_LANG === "en" ? en : pt; }
  if (!(window.__WHATRUST_WINDOWS__ || window.__WHATRUST_SINGLE__) || location.origin !== "https://web.whatsapp.com") return;
  var state = { accounts: [], current_id: "", native_notifications: false, header_mode: "default", switch_style: "classic" };
  var misses = 0, host, root, menu, gear, accountButton, accountName, accountBadge, status, lastReport = "", observer, scheduled, resizeObserver, resizeTarget, themeObserver, tabs, appliedAccountTheme = "", tintStyle, tintApplied = "";
  function call(cmd, args) { var t=window.__TAURI__;if(!t||!t.core)return Promise.resolve(null);return t.core.invoke(cmd, args).catch(function () { return null; }); }
  function button(text, fn) { var b=document.createElement("button");b.type="button";b.textContent=text;b.addEventListener("click",function(e){e.stopPropagation();fn();});return b; }
  function openPanel() { if(menu.open)menu.close();call("open_app_panel"); }
  function positionMenu(){var r=accountButton.getBoundingClientRect(),below=Math.max(0,innerHeight-12-r.bottom-8),above=Math.max(0,r.top-20),natural=menu.scrollHeight+2,down=below>=natural||below>=above;menu.style.maxHeight=Math.max(40,Math.min(innerHeight-24,down?below:above))+"px";var height=menu.offsetHeight;menu.style.top=Math.max(12,Math.min(down?r.bottom+8:r.top-height-8,innerHeight-height-12))+"px";menu.style.left=Math.max(12,Math.min(r.left,innerWidth-menu.offsetWidth-12))+"px";}

  // Issue #180: an account may override the app-wide theme. Set it once per
  // change (a mutation here re-triggers the observer below), then let the
  // account's own colour identify its tab.
  function applyAccountTheme(){
    var own=state.accounts.find(function(a){return a.id===state.current_id;});
    var theme=own&&own.theme;
    theme=theme==="light"||theme==="dark"?theme:"";
    if(theme===appliedAccountTheme)return;
    appliedAccountTheme=theme;
    var el=document.documentElement;
    if(theme){el.style.colorScheme=theme;el.setAttribute("data-wr-account-theme",theme);}
    else{el.style.removeProperty("color-scheme");el.removeAttribute("data-wr-account-theme");}
  }
  // Mix an identity colour with the surface it tints, so the text of outgoing
  // bubbles stays readable instead of turning black-on-green.
  function mixColor(hex, dark, amount){
    var base=dark?16:255;
    var channel=function(from,to){return Math.round(from*amount+to*(1-amount)).toString(16).padStart(2,"0");};
    return "#"+channel(parseInt(hex.slice(1,3),16),base)+channel(parseInt(hex.slice(3,5),16),base)+channel(parseInt(hex.slice(5,7),16),base);
  }
  // Issue #180: carry the shown account's identity colour into WhatsApp's own
  // chat surface. A single <style> in <head> is enough: text edits there are
  // not observed (the observer watches attributes), so this cannot loop.
  function applyAccountTint(){
    if(window.__WHATRUST_NO_OVERLAY)return;
    var own=state.accounts.find(function(a){return a.id===state.current_id;});
    var color=own&&own.color;
    if(!/^#[0-9a-f]{6}$/i.test(color||""))color="";
    var dark=appliedAccountTheme==="dark"||(!appliedAccountTheme&&matchMedia("(prefers-color-scheme: dark)").matches);
    var signature=color+"|"+dark;
    if(signature===tintApplied)return;
    tintApplied=signature;
    if(!tintStyle){tintStyle=document.createElement("style");tintStyle.id="__whatrust_chat_tint";document.head.appendChild(tintStyle);}
    if(!color){tintStyle.textContent="";return;}
    var bubble=mixColor(color,dark,dark?0.38:0.18);
    tintStyle.textContent=":root{--wr-account-color:"+color+"!important;--outgoing-background:"+bubble+"!important;--outgoing-background-lighter:"+bubble+"!important}"
      +'[data-id^="true_"] .bubble{background:var(--outgoing-background)!important}';
  }
  function draw() {
    if(!accountButton)return;
    applyAccountTheme();
    applyAccountTint();
    // Issue #219: the single header mode drives the tab strip; switch_style
    // stays as a compatibility fallback for an older bridge state payload.
    var tabsOn=state.header_mode==="tabs" || (!state.header_mode && state.switch_style==="tabs");
    if(tabs){
      tabs.hidden=!tabsOn;
      if(tabsOn){
        tabs.replaceChildren();
        state.accounts.forEach(function(a){
          var tab=button("",function(){if(menu.open)menu.close();call("switch_account",{id:a.id});});
          tab.className="tab";tab.setAttribute("role","tab");
          tab.setAttribute("aria-selected",String(a.id===state.current_id));
          tab.style.setProperty("--tab-color",/^#[0-9a-f]{6}$/i.test(a.color||"")?a.color:"#1DAA61");
          var dot=document.createElement("span");dot.className="tab-dot";dot.setAttribute("aria-hidden","true");
          var label=document.createElement("span");label.className="tab-name";label.textContent=a.name;
          tab.append(dot,label);
          if(a.unread){var count=document.createElement("span");count.className="tab-count";count.textContent=a.unread>99?"99+":String(a.unread);tab.appendChild(count);}
          tab.title=a.name+(a.unread?" · "+a.unread:"");
          tabs.appendChild(tab);
        });
      }
    }
    accountButton.hidden=tabsOn;
    host.style.cssText=tabsOn
      ?"display:inline-flex;align-items:center;flex:1 1 auto;min-width:0;max-width:none;margin-inline-start:8px;align-self:center"
      :"display:inline-flex;align-items:center;flex:0 0 auto;min-width:84px;max-width:200px;margin-inline-start:8px;align-self:center";
    var focusKey=root.activeElement && root.activeElement.dataset.item;
    var keepFocus=menu.open && !!focusKey;
    var own=state.accounts.find(function(a){return a.id===state.current_id;});
    accountName.textContent=own ? own.name : L("Contas","Accounts","Hesaplar");
    accountBadge.textContent=own && own.unread ? String(own.unread>99?"99+":own.unread) : "";
    accountBadge.hidden=!accountBadge.textContent;
    accountButton.setAttribute("aria-label",L("Trocar conta","Switch account","Hesap değiştir")+(own?": "+own.name:"")+(own&&own.unread?" · "+own.unread+L(" conversas não lidas"," unread chats"," okunmamış sohbet"):""));
    accountButton.title=own ? L("Conta: ","Account: ","Hesap: ")+own.name+L(" — Trocar conta"," — Switch account"," — Hesap değiştir") : L("Trocar conta do WhatsApp","Switch WhatsApp account","WhatsApp hesabını değiştir");
    gear.setAttribute("aria-label",L("Configurações do whatRust","whatRust settings","whatRust ayarları"));gear.title=L("Configurações do whatRust","whatRust settings","whatRust ayarları");menu.setAttribute("aria-label",L("Contas do whatRust","whatRust accounts","whatRust hesapları"));
    menu.replaceChildren();
    var title=document.createElement("h2");title.textContent=L("Suas contas","Your accounts","Hesaplarınız");menu.appendChild(title);
    state.accounts.forEach(function(a){var b=button(a.name+(a.unread?" · "+a.unread+L(" conversas não lidas"," unread chats"," okunmamış sohbet"):""),function(){menu.close();call("switch_account",{id:a.id});});b.setAttribute("aria-current",String(a.id===state.current_id));b.dataset.item=a.id;menu.appendChild(b);});
    var manage=button(L("Gerenciar contas e configurações","Manage accounts and settings","Hesapları ve ayarları yönet"),openPanel);manage.dataset.item="manage";menu.appendChild(manage);
    var close=button(L("Fechar","Close","Kapat"),function(){menu.close();});close.dataset.item="close";menu.appendChild(close);
    status=document.createElement("p");status.setAttribute("role","status");status.textContent=own?L("Conta atual: ","Current account: ","Geçerli hesap: ")+own.name:L("Escolha uma conta","Choose an account","Bir hesap seçin");menu.appendChild(status);
    if(menu.open)positionMenu();
    if(keepFocus){var restore=Array.from(menu.querySelectorAll("button")).find(function(b){return b.dataset.item===focusKey;})||menu.querySelector("button");if(restore)restore.focus();}
  }
  window.__wrRelang=function(){if(accountButton)draw();};
  window.__whatrustState=function(next){if(!next)return;state=next;window.__whatrustPreferNative=!!next.native_notifications;window.__whatrustNotificationEpoch=next.notification_epoch||0;window.__whatrustLocked=!!next.notifications_locked;draw();};
  function create(){
    host=document.createElement("span");host.id="__whatrust_controls";host.setAttribute("data-whatrust","controls");
    host.style.cssText="display:inline-flex;align-items:center;flex:0 0 auto;min-width:84px;max-width:200px;margin-inline-start:8px;align-self:center";
    root=host.attachShadow({mode:"open"});
    var style=document.createElement("style");style.textContent=`
      :host{color:inherit;font:13px system-ui}*{box-sizing:border-box}
      button{font:inherit;cursor:pointer;border:0;background:transparent;color:inherit}
      button:hover{background:light-dark(#0a0a0a0a,#ffffff14)}button:focus-visible{outline:2px solid #21c063;outline-offset:2px}
      .bar{display:flex;align-items:center;gap:4px;flex:none;height:40px}
      .bar>button{display:inline-flex;align-items:center;justify-content:center;flex:none;height:40px;min-width:40px;padding:8px;border-radius:50%}
      .bar>.account{position:relative;gap:6px;border-radius:20px}
       /* Windows 11 / Fluent inspired light tab strip. The strip stays a calm
          neutral surface; each tab's own colour is the dot and the underline
          of the selected tab, so several accounts read at a glance. */
       .tabs{display:flex;align-items:stretch;gap:2px;flex:1 1 auto;min-width:0;height:40px;padding:3px 4px 0;overflow-x:auto;overflow-y:hidden;scrollbar-width:none;border-radius:9px;color-scheme:light dark;background:light-dark(#f3f3f3,#303030)}
       .tabs::-webkit-scrollbar{display:none}
       .tab{position:relative;display:inline-flex;align-items:center;gap:6px;flex:0 1 168px;min-width:52px;max-width:168px;height:32px;margin:0;padding:0 10px;border-radius:7px 7px 0 0;background:transparent;color:light-dark(#242424,#f2f2f2);font-weight:500;white-space:nowrap;overflow:hidden}
       .tab:hover:not([aria-selected="true"]){background:light-dark(#00000010,#ffffff12)}
       .tab[aria-selected="true"]{background:light-dark(#fff,#3b3b3b);box-shadow:0 -1px 4px #0000001f;color:light-dark(#111,#fff)}
       .tab[aria-selected="true"]::after{content:"";position:absolute;inset-inline:8px;bottom:0;height:3px;border-radius:3px 3px 0 0;background:var(--tab-color,#1DAA61)}
       .tab-dot{flex:none;width:8px;height:8px;border-radius:50%;background:var(--tab-color,#1DAA61)}
       .tab-name{overflow:hidden;text-overflow:ellipsis;white-space:nowrap}
       .tab-count{flex:none;min-width:16px;height:16px;padding:0 4px;border-radius:8px;background:var(--tab-color,#1DAA61);color:#0a0a0a;font:10px/16px system-ui;text-align:center}
      .account-name{max-width:80px;overflow:hidden;text-overflow:ellipsis;white-space:nowrap;font-weight:500}
      :host([data-compact="true"]) .account-name{display:none}
      .badge{flex:none;min-width:16px;height:16px;padding:0 4px;border-radius:9px;background:#21c063;color:#0a0a0a;font:10px/16px system-ui;text-align:center}
      :host([data-compact="true"]) .badge{position:absolute;inset-inline-end:0;top:0}
      [hidden]{display:none!important}svg{width:24px;height:24px;flex:none;stroke:currentColor;fill:none;stroke-width:1.7;stroke-linecap:round;stroke-linejoin:round}
      dialog{color-scheme:light dark;color:light-dark(#0a0a0a,#fafafa);background:light-dark(#fff,#232626);border:1px solid #8882;border-radius:8px;box-shadow:0 2px 12px #0005;width:320px;max-width:calc(100vw - 24px);max-height:calc(100vh - 24px);overflow:auto;padding:12px 8px;inset:auto;margin:0;scrollbar-width:thin;scrollbar-color:rgba(134,150,160,.45) transparent}
      dialog::-webkit-scrollbar{width:8px}dialog::-webkit-scrollbar-track{background:transparent}dialog::-webkit-scrollbar-thumb{background-color:rgba(134,150,160,.45);border:2px solid transparent;border-radius:4px;background-clip:padding-box}
      dialog::backdrop{background:transparent}dialog button{overflow-wrap:anywhere;display:block;width:100%;text-align:left;margin:5px 0;padding:10px 12px;border-radius:8px}
      h2{font-size:16px;font-weight:600;margin:4px 12px 10px}p{overflow-wrap:anywhere;font-size:12px;opacity:.65;margin:12px 12px 4px}dialog [aria-current=true]{background:#8696a01f;font-weight:600}
    `;
    var bar=document.createElement("span");bar.className="bar";
    tabs=document.createElement("span");tabs.className="tabs";tabs.setAttribute("role","tablist");tabs.setAttribute("aria-label",L("Contas","Accounts"));tabs.hidden=true;
    accountButton=button("Contas",function(){draw();if(!menu.open)menu.showModal();positionMenu();accountButton.setAttribute("aria-expanded","true");var b=menu.querySelector("button");if(b)b.focus();});accountButton.className="account";accountButton.textContent="";
    var people=document.createElementNS("http://www.w3.org/2000/svg","svg"),peoplePath=document.createElementNS("http://www.w3.org/2000/svg","path");people.setAttribute("viewBox","0 0 24 24");people.setAttribute("aria-hidden","true");peoplePath.setAttribute("d","M16 21v-2a4 4 0 0 0-4-4H6a4 4 0 0 0-4 4v2 M16 3a4 4 0 0 1 0 8 M22 21v-2a4 4 0 0 0-3-3.87 M13 7a4 4 0 1 1-8 0a4 4 0 0 1 8 0");people.appendChild(peoplePath);
    accountName=document.createElement("span");accountName.className="account-name";
    accountBadge=document.createElement("span");accountBadge.className="badge";accountBadge.setAttribute("aria-hidden","true");
    accountButton.append(people,accountName,accountBadge);accountButton.setAttribute("aria-haspopup","dialog");accountButton.setAttribute("aria-expanded","false");
    gear=button("⚙",openPanel);gear.setAttribute("aria-label","Configurações do whatRust");gear.title="Configurações do whatRust";
    gear.textContent="";
    // Gear path: Lucide "settings" icon (ISC licence, https://lucide.dev).
    var svg=document.createElementNS("http://www.w3.org/2000/svg","svg"),path=document.createElementNS("http://www.w3.org/2000/svg","path");svg.setAttribute("viewBox","0 0 24 24");svg.setAttribute("aria-hidden","true");path.setAttribute("d","M9.671 4.136a2.34 2.34 0 0 1 4.659 0 2.34 2.34 0 0 0 3.319 1.915 2.34 2.34 0 0 1 2.33 4.033 2.34 2.34 0 0 0 0 3.831 2.34 2.34 0 0 1-2.33 4.033 2.34 2.34 0 0 0-3.319 1.915 2.34 2.34 0 0 1-4.659 0 2.34 2.34 0 0 0-3.32-1.915 2.34 2.34 0 0 1-2.33-4.033 2.34 2.34 0 0 0 0-3.831A2.34 2.34 0 0 1 6.35 6.051a2.34 2.34 0 0 0 3.319-1.915 M15 12a3 3 0 1 1-6 0 3 3 0 0 1 6 0");svg.appendChild(path);gear.appendChild(svg);
    menu=document.createElement("dialog");menu.setAttribute("aria-label","Contas do whatRust");menu.addEventListener("click",function(e){var r=menu.getBoundingClientRect();if(e.target===menu&&(e.clientX<r.left||e.clientX>r.right||e.clientY<r.top||e.clientY>r.bottom))menu.close();});menu.addEventListener("close",function(){accountButton.setAttribute("aria-expanded","false");accountButton.focus();});
    bar.append(tabs,accountButton,gear);root.append(style,bar,menu);draw();
  }
  function resolvedTheme(){
    var candidate=(!host||!host.isConnected)&&anchor();var header=(host&&host.closest("header"))||(candidate&&candidate.header),c=header&&getComputedStyle(header).color;
    var rgb=c&&c.match(/[\d.]+/g);
    if(rgb&&rgb.length>=3)return .2126*+rgb[0]+.7152*+rgb[1]+.0722*+rgb[2]>140?"dark":"light";
    return matchMedia("(prefers-color-scheme: dark)").matches?"dark":"light";
  }
  function report(mounted,detector){var theme=resolvedTheme();if(root){root.host.style.colorScheme=theme;}var loaded=!!document.getElementById("pane-side");var value=mounted+":"+detector+":"+loaded+":"+theme;if(value===lastReport)return;lastReport=value;if(mounted&&host){var h=host.closest("header").getBoundingClientRect(),r=host.getBoundingClientRect();call("dlog",{msg:"controls: safe horizontal header="+Math.round(h.width)+"x"+Math.round(h.height)+" controls="+Math.round(r.width)+"x"+Math.round(r.height)});}var t=window.__TAURI__;if(!t||!t.core){lastReport="";return;}t.core.invoke("report_integration",{mounted:mounted,detector:detector,loaded:loaded,theme:theme}).catch(function(){lastReport="";});}
  function horizontal(e){
    var r=e.getBoundingClientRect(),style=getComputedStyle(e);
    return r.width>=260 && r.height>=36 && r.height<=100 && r.width>r.height*2 && style.visibility!=="hidden" && style.display!=="none";
  }
  function anchor(){
    var side=document.getElementById("side")||document.getElementById("pane-side"),sideBox=side&&side.getBoundingClientRect();
    var candidates=Array.from(document.querySelectorAll("#app header,#app [role=banner]"))
      .filter(function(e){
        if(e.closest("#main")||!horizontal(e))return false;
        var r=e.getBoundingClientRect();
        // In current WhatsApp the conversation-list header is a sibling of #side.
        // Its navigation rail is ALSO a header. Never select by document order.
        if(sideBox && sideBox.width>0)return Math.abs(r.left-sideBox.left)<=24 && Math.abs(r.width-sideBox.width)<=48 && (side.contains(e)||(r.bottom<=sideBox.top+4 && sideBox.top-r.bottom<=100));
        return !!e.querySelector("h1,h2,[role=heading]");
      });
    var header=candidates.find(function(e){return !candidates.some(function(other){return other!==e&&e.contains(other);});});
    if(!header)return null;
    var width=header.getBoundingClientRect().width;
    // Use the existing horizontal action row, not an outer header whose child
    // already occupies all available width. Do not alter WhatsApp's CSS.
    var rows=Array.from(header.querySelectorAll("div,section")).slice(0,32).filter(function(e){
      var c=getComputedStyle(e),r=e.getBoundingClientRect();return horizontal(e)&&c.display==="flex"&&c.flexDirection==="row"&&r.width>=width-48&&!!e.querySelector("button,[role=button]");
    });
    var row=rows.find(function(e){return !rows.some(function(other){return other!==e&&e.contains(other);});});
    if(!row){var c=getComputedStyle(header);if(c.display!=="flex"||c.flexDirection!=="row")return null;row=header;}
    return {header:header,row:row};
  }
  function fits(target){
    var area=target.header.getBoundingClientRect(),r=host.getBoundingClientRect();
    // 1px tolerance everywhere: at fractional device-pixel ratios (150% scaling at
    // 85% zoom) the 84x40 controls snap to 83.9 one frame and 84 the next.
    if(r.width<83||r.height<35||r.left<area.left-1||r.right>area.right+1||r.top<area.top-1||r.bottom>area.bottom+1)return false;
    return !Array.from(target.header.querySelectorAll("button,[role=button],h1,h2,[role=heading]")).some(function(e){
      if(host.contains(e))return false;var b=e.getBoundingClientRect();return b.width>0&&b.height>0&&r.left<b.right-1&&r.right>b.left+1&&r.top<b.bottom-1&&r.bottom>b.top+1;
    });
  }
  function mount(){
    // Issue #95: with page overlays off we never touch WhatsApp's header; only
    // the message adapter below keeps running (native notifications need it).
    if(window.__WHATRUST_NO_OVERLAY){if(host&&host.isConnected)host.remove();report(false,messageRows().length>0);scanMessages();if(observer)observer.takeRecords();return;}
    var target=anchor();if(!host)create();
    var resizeNode=document.getElementById("side")||document.documentElement;
    if(resizeObserver&&resizeTarget!==resizeNode){resizeObserver.disconnect();resizeObserver.observe(resizeNode);resizeTarget=resizeNode;}
    if(target){
      host.dataset.compact=String(target.header.getBoundingClientRect().width<560);
      if(host.parentNode!==target.row){if(menu.open)menu.close();target.row.appendChild(host);}
      if(!fits(target)&&host.dataset.compact!=="true")host.dataset.compact="true";
      // Issue #95: opening/closing the contact drawer re-lays the header out for
      // a few frames. Removing the controls on the first bad measurement made
      // the top bar flicker; only give up after several consecutive misses.
      if(!fits(target)){if(host.isConnected&&++misses<4)schedule();else{host.remove();target=null;misses=0;}}else misses=0;
    }else if(host.isConnected){if(++misses<4)schedule();else{host.remove();misses=0;}}
    report(!!target,messageRows().length>0);
    scanMessages();
    if(menu.open)positionMenu();
    // Consume our own insertion/removal records after processing this layout.
    // Otherwise an unsuitable header causes append/remove retries every 200ms.
    if(observer)observer.takeRecords();
  }
  function schedule(){if(scheduled)return;scheduled=setTimeout(function(){scheduled=0;mount();},200);}
  // Adapter contract: only mounted message IDs/direction and explicit mute state.
  // No React internals, message text, chat names, or contacts are read.
  var cursor=null, chat=null, baseline=0, muteKnown=null, sent=new Set(), lastMenuText="", menuChat=null, menuTime=0;
  document.addEventListener("click",function(e){var item=e.target.closest && e.target.closest("[role=menuitem]");if(item){muteKnown=null;return;}var control=e.target.closest && e.target.closest("#main header button,#main header [role=button]");if(control){menuChat=chat;menuTime=Date.now();}},true);
  function messageRows(){var main=document.getElementById("main");return main?Array.from(main.querySelectorAll("[data-id]")).filter(function(e){return /^(true|false)_[^_]+_.+/.test(e.getAttribute("data-id")||"");}):[];}
  function muteState(){
    var main=document.getElementById("main");if(!main)return null;
    if(main.querySelector('header[data-muted="true"], header [data-muted="true"], header [data-icon="muted"], header [data-icon="muted-alt"]'))return true;
    if(main.querySelector('header[data-muted="false"], header [data-muted="false"]'))return false;
    // Only explicit, visible actions prove the opposite current state. These
    // bounded labels belong to this adapter, never to the mounting algorithm.
    var actions=Array.from(document.querySelectorAll('[role="menuitem"],[role="menu"] button,[role="menu"] [role="button"]')).filter(function(e){return e.getClientRects().length;});
    var text=actions.map(function(e){return e.textContent.trim().toLowerCase();}).join("|");
    if(menuChat===chat && Date.now()-menuTime<5000 && text){lastMenuText=text;if(actions.some(function(e){return /^(unmute notifications|reativar notificações|ativar notificações)$/.test(e.textContent.trim().toLowerCase());}))muteKnown=true;
      else if(actions.some(function(e){return /^(mute notifications|silenciar notificações)$/.test(e.textContent.trim().toLowerCase());}))muteKnown=false;}
    return muteKnown;
  }
  async function send(row,muted){
    var id=row.getAttribute("data-id");if(sent.has(id))return;sent.add(id);if(sent.size>1024)sent.delete(sent.values().next().value);
    if(!crypto.subtle)return;
    var bytes=await crypto.subtle.digest("SHA-256",new TextEncoder().encode(id));
    var key=Array.from(new Uint8Array(bytes)).map(function(b){return b.toString(16).padStart(2,"0");}).join("");
    await call("report_message_signal",{signal:{id:key,active:true,muted:muted}});
  }
  function scanMessages(){
    var rows=messageRows();if(!rows.length){cursor=null;chat=null;return;}
    var end=rows[rows.length-1].getAttribute("data-id"), current=end.split("_")[1];
    if(current!==chat){chat=current;cursor=end;baseline=Date.now();muteKnown=null;lastMenuText="";rows.forEach(function(r){sent.add(r.getAttribute("data-id"));});return;}
    var muted=muteState();
    if(end===cursor)return;
    var index=rows.findIndex(function(r){return r.getAttribute("data-id")===cursor;});
    cursor=end;
    // Disappearing anchor = virtualization/reconnect/history, not proof of news.
    if(index<0 || Date.now()-baseline<2500)return;
    rows.slice(index+1).filter(function(r){return r.getAttribute("data-id").startsWith("false_");}).forEach(function(r){send(r,muted);});
  }
  function start(){
    if(!document.body)return;
    observer=new MutationObserver(function(records){if(records.some(function(r){return !host || !host.contains(r.target);}))schedule();});
    observer.observe(document.body,{subtree:true,childList:true,attributes:true,attributeFilter:["data-id","data-muted"]});
    if(window.ResizeObserver)resizeObserver=new ResizeObserver(schedule);
    themeObserver=new MutationObserver(schedule);
    themeObserver.observe(document.documentElement,{attributes:true,attributeFilter:["class","style","data-theme"]});
    themeObserver.observe(document.body,{attributes:true,attributeFilter:["class","style","data-theme"]});
    window.addEventListener("resize",mount);
    mount();call("integration_state").then(window.__whatrustState);
    setInterval(function(){call("integration_state").then(window.__whatrustState);mount();},10000);
    window.addEventListener("pagehide",function(){observer.disconnect();if(resizeObserver)resizeObserver.disconnect();themeObserver.disconnect();window.removeEventListener("resize",mount);if(tintStyle){tintStyle.remove();tintStyle=null;}});
  }
  if(document.body)start();else document.addEventListener("DOMContentLoaded",start,{once:true});
})();
