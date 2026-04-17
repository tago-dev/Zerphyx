@echo off
setlocal EnableDelayedExpansion

REM CRITICO: Quando o .bat e executado "como administrador" pelo Explorer,
REM o CWD padrao vira C:\Windows\System32. Forcamos o CWD para a pasta do script.
pushd "%~dp0"

REM ============================================================
REM  Zerphyx build script
REM  1) PyInstaller -> dist\Zerphyx\Zerphyx.exe (onedir)
REM  2) Inno Setup  -> dist\installer\Zerphyx-Setup-<ver>.exe
REM ============================================================

echo [0/3] Diretorio de build: %CD%
where python >nul 2>&1
if errorlevel 1 (
    echo ERRO: python nao encontrado no PATH desta sessao admin.
    echo       Reinstale o Python marcando "Add to PATH" ou rode sem admin.
    goto :err
)
python --version

echo.
echo [1/3] Instalando/atualizando PyInstaller...
python -m pip install --upgrade pyinstaller
if errorlevel 1 goto :err

echo.
echo [2/3] Compilando Zerphyx com PyInstaller...
if exist build rmdir /s /q build
if exist dist\Zerphyx rmdir /s /q dist\Zerphyx
python -m PyInstaller zerphyx.spec --noconfirm
if errorlevel 1 goto :err

echo.
echo [3/3] Gerando instalador Inno Setup...
set "ISCC="
if exist "%ProgramFiles(x86)%\Inno Setup 6\ISCC.exe" set "ISCC=%ProgramFiles(x86)%\Inno Setup 6\ISCC.exe"
if exist "%ProgramFiles%\Inno Setup 6\ISCC.exe" set "ISCC=%ProgramFiles%\Inno Setup 6\ISCC.exe"

if "!ISCC!"=="" (
    echo AVISO: Inno Setup nao encontrado. Instale em https://jrsoftware.org/isdl.php
    echo        O executavel standalone foi gerado em: dist\Zerphyx\Zerphyx.exe
    goto :done
)

"!ISCC!" installer.iss
if errorlevel 1 goto :err

echo.
echo ============================================================
echo  Build concluido com sucesso.
echo  Executavel : dist\Zerphyx\Zerphyx.exe
echo  Instalador : dist\installer\Zerphyx-Setup-1.0.0.exe
echo ============================================================
goto :done

:err
echo.
echo ============================================================
echo  BUILD FALHOU. Verifique os erros acima.
echo ============================================================
popd
endlocal
pause
exit /b 1

:done
popd
endlocal
pause
