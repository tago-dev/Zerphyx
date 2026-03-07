@echo off
REM Compila o Zerphyx em um único .exe para Windows 10
REM Execute na pasta raiz do projeto: build.bat

echo Instalando PyInstaller se necessario...
pip install pyinstaller

echo.
echo Compilando Zerphyx (um unico arquivo)...
pyinstaller --onefile ^
    --windowed ^
    --name Zerphyx ^
    --add-data "assets\imagens;assets\imagens" ^
    --hidden-import PyQt6.sip ^
    main.py

echo.
echo Pronto! O executavel esta em: dist\Zerphyx.exe
pause
