; Ganchos do instalador NSIS do Tauri (bundle.windows.nsis.installerHooks).
;
; "Abrir com" para .xlsx e .csv (spec 35 R27), .pdf (spec 36 R10) e .docx (spec 50 R23). O `bundle.fileAssociations`
; do Tauri não serve: ele troca o valor padrão de `Software\Classes\.ext`
; e tomaria o lugar do Excel e do Word. Aqui o Papeo só se registra como opção:
; - ProgID próprio `Papeo.xlsx`/`Papeo.csv`/`Papeo.pdf`/`Papeo.docx` com o comando de abrir;
; - o ProgID na lista `OpenWithProgids` da extensão (sem mexer no padrão);
; - `Applications\<exe>` com `SupportedTypes`, para a lista "Abrir com".
; SHCTX segue o modo da instalação (por usuário: HKCU).

!macro PAPEO_OPEN_WITH EXT DESC
  WriteRegStr SHCTX "Software\Classes\Papeo.${EXT}" "" "${DESC}"
  WriteRegStr SHCTX "Software\Classes\Papeo.${EXT}\DefaultIcon" "" "$\"$INSTDIR\${MAINBINARYNAME}.exe$\",0"
  WriteRegStr SHCTX "Software\Classes\Papeo.${EXT}\shell\open\command" "" "$\"$INSTDIR\${MAINBINARYNAME}.exe$\" $\"%1$\""
  WriteRegStr SHCTX "Software\Classes\.${EXT}\OpenWithProgids" "Papeo.${EXT}" ""
  WriteRegStr SHCTX "Software\Classes\Applications\${MAINBINARYNAME}.exe\SupportedTypes" ".${EXT}" ""
!macroend

!macro PAPEO_OPEN_WITH_REMOVE EXT
  DeleteRegValue SHCTX "Software\Classes\.${EXT}\OpenWithProgids" "Papeo.${EXT}"
  DeleteRegKey SHCTX "Software\Classes\Papeo.${EXT}"
!macroend

!macro NSIS_HOOK_POSTINSTALL
  !insertmacro PAPEO_OPEN_WITH "xlsx" "Planilha do Excel"
  !insertmacro PAPEO_OPEN_WITH "csv" "CSV"
  !insertmacro PAPEO_OPEN_WITH "pdf" "Documento PDF"
  !insertmacro PAPEO_OPEN_WITH "docx" "Documento do Word"
  WriteRegStr SHCTX "Software\Classes\Applications\${MAINBINARYNAME}.exe" "FriendlyAppName" "${PRODUCTNAME}"
  WriteRegStr SHCTX "Software\Classes\Applications\${MAINBINARYNAME}.exe\DefaultIcon" "" "$\"$INSTDIR\${MAINBINARYNAME}.exe$\",0"
  WriteRegStr SHCTX "Software\Classes\Applications\${MAINBINARYNAME}.exe\shell\open\command" "" "$\"$INSTDIR\${MAINBINARYNAME}.exe$\" $\"%1$\""
  !insertmacro UPDATEFILEASSOC
!macroend

; Depois de remover os arquivos (a desinstalação cancelada com o app
; aberto não perde o registro).
!macro NSIS_HOOK_POSTUNINSTALL
  ; Na atualização o instalador novo registra de novo: nada a apagar.
  ${If} $UpdateMode <> 1
    !insertmacro PAPEO_OPEN_WITH_REMOVE "xlsx"
    !insertmacro PAPEO_OPEN_WITH_REMOVE "csv"
    !insertmacro PAPEO_OPEN_WITH_REMOVE "pdf"
    !insertmacro PAPEO_OPEN_WITH_REMOVE "docx"
    DeleteRegKey SHCTX "Software\Classes\Applications\${MAINBINARYNAME}.exe"
    !insertmacro UPDATEFILEASSOC
  ${EndIf}
!macroend
