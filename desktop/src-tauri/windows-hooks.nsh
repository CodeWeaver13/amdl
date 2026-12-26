; The legacy desktop backend lived under the bundled runtime. Data is in a separate profile.
!macro NSIS_HOOK_POSTINSTALL
  Delete "$INSTDIR\amdl-runtime\bin\amdl-web.exe"
!macroend
