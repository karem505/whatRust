; Explicit AppUserModelID registration for Windows toast notifications.
; The runtime in src-tauri/src/aumid.rs is a fallback for raw-exe launches;
; this hook makes the registry entry exist as soon as the installer finishes.

!macro NSIS_HOOK_POSTINSTALL
  WriteRegStr HKCU "Software\Classes\AppUserModelId\com.karem.whatrust" "DisplayName" "${PRODUCTNAME}"
!macroend

!macro NSIS_HOOK_POSTUNINSTALL
  ${If} $UpdateMode <> 1
    DeleteRegKey HKCU "Software\Classes\AppUserModelId\com.karem.whatrust"
  ${EndIf}
!macroend
