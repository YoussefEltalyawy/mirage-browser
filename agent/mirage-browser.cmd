@echo off
set MIRAGE_NODE_MAJOR=
for /f %%v in ('node -p "process.versions.node.match(/^[0-9]+/)[0]" 2^>nul') do set MIRAGE_NODE_MAJOR=%%v
if "%MIRAGE_NODE_MAJOR%"=="" goto neednode
if %MIRAGE_NODE_MAJOR% LSS 22 goto neednode
node "%~dp0mirage-browser.mjs" %*
exit /b %ERRORLEVEL%
:neednode
echo mirage-browser needs Node.js 22+ - https://nodejs.org 1>&2
exit /b 2
