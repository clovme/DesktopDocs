; 安装目录仍用 productName（C:\Program Files\DesktopDocs），
; 只把用户看到的快捷方式改成「文档笔记」。
!macro NSIS_HOOK_POSTINSTALL
  IfFileExists "$DESKTOP\DesktopDocs.lnk" 0 dd_desktop_done
    Delete "$DESKTOP\文档笔记.lnk"
    Rename "$DESKTOP\DesktopDocs.lnk" "$DESKTOP\文档笔记.lnk"
  dd_desktop_done:
  IfFileExists "$SMPROGRAMS\DesktopDocs.lnk" 0 dd_start_done
    Delete "$SMPROGRAMS\文档笔记.lnk"
    Rename "$SMPROGRAMS\DesktopDocs.lnk" "$SMPROGRAMS\文档笔记.lnk"
  dd_start_done:
!macroend

; 卸载器按 productName 只会删 DesktopDocs.lnk，这里补删改名后的中文快捷方式。
!macro NSIS_HOOK_PREUNINSTALL
  Delete "$DESKTOP\文档笔记.lnk"
  Delete "$SMPROGRAMS\文档笔记.lnk"
!macroend
