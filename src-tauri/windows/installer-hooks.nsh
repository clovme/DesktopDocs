; 安装目录仍用 productName（C:\Program Files\DesktopDocs），
; 但用户看到的桌面 / 开始菜单快捷方式固定叫「文档笔记」。

; 关闭安装器自带的快捷方式创建：它用的是 productName，而且图形安装的
; “创建桌面快捷方式”是在安装区段结束后才执行，事后改名会被它重新盖回来。
; 这里统一在 POSTINSTALL 里用中文名创建，后面的完成页只会看到 NoShortcutMode 并直接返回。
!macro NSIS_HOOK_PREINSTALL
  StrCpy $NoShortcutMode 1
!macroend

!macro NSIS_HOOK_POSTINSTALL
  ; 清掉旧版本 / 错误流程可能留下的英文快捷方式
  Delete "$DESKTOP\DesktopDocs.lnk"
  Delete "$SMPROGRAMS\DesktopDocs.lnk"
  Delete "$SMPROGRAMS\文档笔记.lnk"

  ; 桌面
  Delete "$DESKTOP\文档笔记.lnk"
  CreateShortcut "$DESKTOP\文档笔记.lnk" "$INSTDIR\DesktopDocs.exe"
  !insertmacro SetLnkAppUserModelId "$DESKTOP\文档笔记.lnk"

  ; 开始菜单（当前没有配置 startMenuFolder，直接放在 Programs 下）
  CreateShortcut "$SMPROGRAMS\文档笔记.lnk" "$INSTDIR\DesktopDocs.exe"
  !insertmacro SetLnkAppUserModelId "$SMPROGRAMS\文档笔记.lnk"
!macroend

; 卸载器按 productName 只会删 DesktopDocs.lnk，这里补删中文快捷方式。
!macro NSIS_HOOK_PREUNINSTALL
  Delete "$DESKTOP\文档笔记.lnk"
  Delete "$SMPROGRAMS\文档笔记.lnk"
!macroend
