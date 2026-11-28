; Instalador do prompt3d para Windows (NSIS 3, Modern UI 2).
; Instalação por usuário: não pede permissão de administrador.
;
; Definições esperadas (passadas pelo inside-container.sh):
;   VERSION  ex.: 0.1.0
;   BIN      caminho do prompt3d.exe compilado
;   SRCDIR   raiz do projeto
;   OUTDIR   pasta de saída do instalador

Unicode true
SetCompressor /SOLID lzma

!ifndef VERSION
  !error "defina -DVERSION=x.y.z"
!endif

!define APP_NAME "prompt3d"
!define APP_EXE "prompt3d.exe"
!define UNINST_KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\${APP_NAME}"
!define ICON "${SRCDIR}\packaging\windows\icon.ico"

Name "${APP_NAME} ${VERSION}"
OutFile "${OUTDIR}\${APP_NAME}-${VERSION}-setup.exe"
InstallDir "$LOCALAPPDATA\Programs\${APP_NAME}"
InstallDirRegKey HKCU "Software\${APP_NAME}" "InstallDir"
RequestExecutionLevel user
BrandingText "${APP_NAME} ${VERSION}"

VIProductVersion "${VERSION}.0"
VIAddVersionKey /LANG=1046 "ProductName" "${APP_NAME}"
VIAddVersionKey /LANG=1046 "FileDescription" "Instalador do ${APP_NAME}"
VIAddVersionKey /LANG=1046 "FileVersion" "${VERSION}"
VIAddVersionKey /LANG=1046 "ProductVersion" "${VERSION}"
VIAddVersionKey /LANG=1046 "LegalCopyright" "${APP_NAME}"

!include "MUI2.nsh"

!define MUI_ICON "${ICON}"
!define MUI_UNICON "${ICON}"
!define MUI_ABORTWARNING
!define MUI_WELCOMEPAGE_TITLE "Instalar o ${APP_NAME}"
!define MUI_WELCOMEPAGE_TEXT "O ${APP_NAME} gera modelos 3D prontos para impressão (3MF/STL, compatíveis com o Bambu Studio) a partir de uma descrição em texto ou de imagens, usando IA, e edita por texto modelos STL/3MF existentes.$\r$\n$\r$\nVocê vai precisar de uma chave da API da Anthropic (platform.claude.com), informada na primeira vez que abrir o app.$\r$\n$\r$\nClique em Avançar para continuar."
!define MUI_FINISHPAGE_RUN "$INSTDIR\${APP_EXE}"
!define MUI_FINISHPAGE_RUN_TEXT "Abrir o ${APP_NAME} agora"
!define MUI_FINISHPAGE_SHOWREADME "$INSTDIR\LEIA-ME.txt"
!define MUI_FINISHPAGE_SHOWREADME_TEXT "Ver o LEIA-ME"
!define MUI_FINISHPAGE_SHOWREADME_NOTCHECKED

!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_COMPONENTS
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH

!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES

!insertmacro MUI_LANGUAGE "PortugueseBR"

Section "${APP_NAME} (obrigatório)" SecMain
  SectionIn RO
  SetOutPath "$INSTDIR"
  File "${BIN}"
  File "${ICON}"
  File "${SRCDIR}\packaging\windows\LEIA-ME.txt"
  SetOutPath "$INSTDIR\exemplos"
  File "${SRCDIR}\examples\*.json"
  SetOutPath "$INSTDIR"

  WriteUninstaller "$INSTDIR\desinstalar.exe"

  CreateDirectory "$SMPROGRAMS\${APP_NAME}"
  CreateShortcut "$SMPROGRAMS\${APP_NAME}\${APP_NAME}.lnk" "$INSTDIR\${APP_EXE}" "" "$INSTDIR\icon.ico" 0
  CreateShortcut "$SMPROGRAMS\${APP_NAME}\Desinstalar ${APP_NAME}.lnk" "$INSTDIR\desinstalar.exe"

  WriteRegStr HKCU "Software\${APP_NAME}" "InstallDir" "$INSTDIR"
  WriteRegStr HKCU "${UNINST_KEY}" "DisplayName" "${APP_NAME}"
  WriteRegStr HKCU "${UNINST_KEY}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${UNINST_KEY}" "Publisher" "${APP_NAME}"
  WriteRegStr HKCU "${UNINST_KEY}" "DisplayIcon" "$INSTDIR\icon.ico"
  WriteRegStr HKCU "${UNINST_KEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${UNINST_KEY}" "UninstallString" '"$INSTDIR\desinstalar.exe"'
  WriteRegStr HKCU "${UNINST_KEY}" "QuietUninstallString" '"$INSTDIR\desinstalar.exe" /S'
  WriteRegDWORD HKCU "${UNINST_KEY}" "NoModify" 1
  WriteRegDWORD HKCU "${UNINST_KEY}" "NoRepair" 1
  ; tamanho estimado em KB
  WriteRegDWORD HKCU "${UNINST_KEY}" "EstimatedSize" 12000
SectionEnd

Section "Atalho na Área de Trabalho" SecDesktop
  CreateShortcut "$DESKTOP\${APP_NAME}.lnk" "$INSTDIR\${APP_EXE}" "" "$INSTDIR\icon.ico" 0
SectionEnd

LangString DESC_SecMain ${LANG_PORTUGUESEBR} "O aplicativo, exemplos e atalhos no Menu Iniciar."
LangString DESC_SecDesktop ${LANG_PORTUGUESEBR} "Cria um atalho para o ${APP_NAME} na Área de Trabalho."
!insertmacro MUI_FUNCTION_DESCRIPTION_BEGIN
  !insertmacro MUI_DESCRIPTION_TEXT ${SecMain} $(DESC_SecMain)
  !insertmacro MUI_DESCRIPTION_TEXT ${SecDesktop} $(DESC_SecDesktop)
!insertmacro MUI_FUNCTION_DESCRIPTION_END

Section "Uninstall"
  Delete "$INSTDIR\${APP_EXE}"
  Delete "$INSTDIR\icon.ico"
  Delete "$INSTDIR\LEIA-ME.txt"
  Delete "$INSTDIR\exemplos\*.json"
  RMDir "$INSTDIR\exemplos"
  Delete "$INSTDIR\desinstalar.exe"
  RMDir "$INSTDIR"

  Delete "$SMPROGRAMS\${APP_NAME}\${APP_NAME}.lnk"
  Delete "$SMPROGRAMS\${APP_NAME}\Desinstalar ${APP_NAME}.lnk"
  RMDir "$SMPROGRAMS\${APP_NAME}"
  Delete "$DESKTOP\${APP_NAME}.lnk"

  DeleteRegKey HKCU "${UNINST_KEY}"
  DeleteRegKey HKCU "Software\${APP_NAME}"
  ; Modelos (Documentos\prompt3d) e configuração/chave (%APPDATA%\prompt3d) são mantidos.
SectionEnd
