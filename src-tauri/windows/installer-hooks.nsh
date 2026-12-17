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

  ; ---------------------------------------------------------------------
  ; .md 文件图标
  ;
  ; 两处 DefaultIcon 都要指过去，因为 Windows 取图标看的是「当时生效的那个
  ; ProgID」：
  ;   1. Software\Classes\Markdown          安装器给关联写的 ProgID
  ;                                          （tauri.conf.json 里 fileAssociations 的 name）
  ;   2. Software\Classes\Applications\DesktopDocs.exe
  ;                                         用户在「打开方式 → 始终」里直接选中 exe 时，
  ;                                         写进 UserChoice 的是这个键，图标也从它取
  ; 只改第 1 处的话，用户手动选过默认程序就还是应用图标。
  ; ---------------------------------------------------------------------
  IfFileExists "$INSTDIR\assets\md-file.ico" 0 md_icon_no
  WriteRegStr SHCTX "Software\Classes\Markdown\DefaultIcon" "" '"$INSTDIR\assets\md-file.ico",0'
  WriteRegStr SHCTX "Software\Classes\Applications\${MAINBINARYNAME}.exe\DefaultIcon" "" '"$INSTDIR\assets\md-file.ico",0'
  md_icon_no:
  WriteRegStr SHCTX "Software\Classes\Markdown\shell\edit" "" "编辑(&E)"
  WriteRegStr SHCTX "Software\Classes\Markdown\shell\edit\command" "" '"$INSTDIR\${MAINBINARYNAME}.exe" "%1"'

  ; 让资源管理器立刻刷新图标缓存
  !insertmacro UPDATEFILEASSOC
!macroend

; 卸载器按 productName 只会删 DesktopDocs.lnk，这里补删中文快捷方式。
; Markdown 关联（连同上面改过的 DefaultIcon）由安装器自己的 APP_UNASSOCIATE 收尾；
; Applications\DesktopDocs.exe 是「打开方式」按 exe 建的键，顺手把我写进去的
; DefaultIcon 撤掉，别留一张指向已删文件的图标。
!macro NSIS_HOOK_PREUNINSTALL
  Delete "$DESKTOP\文档笔记.lnk"
  Delete "$SMPROGRAMS\文档笔记.lnk"
  DeleteRegValue SHCTX "Software\Classes\Applications\${MAINBINARYNAME}.exe\DefaultIcon" ""
!macroend
