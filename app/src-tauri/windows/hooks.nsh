!macro NSIS_HOOK_PREINSTALL
  ; 静默部署固定使用 32 位 Program Files，交互安装保留安装向导中的目录选择。
  IfSilent 0 furnace_install_dir_done
  StrCpy $INSTDIR "$PROGRAMFILES32\Furnace EE"
  SetOutPath "$INSTDIR"
furnace_install_dir_done:
!macroend
