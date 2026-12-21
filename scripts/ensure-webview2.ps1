$ErrorActionPreference = 'Stop'
$registryPath = 'HKLM:\SOFTWARE\WOW6432Node\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}'
$runtime = Get-ItemProperty -Path $registryPath -Name pv -ErrorAction SilentlyContinue
$version = $runtime.pv
if ([string]::IsNullOrWhiteSpace($version)) {
  $installer = Join-Path $env:RUNNER_TEMP 'MicrosoftEdgeWebView2Setup.exe'
  Invoke-WebRequest -Uri 'https://go.microsoft.com/fwlink/p/?LinkId=2124703' -OutFile $installer
  $install = Start-Process -FilePath $installer -ArgumentList @('/silent', '/install') -Wait -PassThru
  if ($install.ExitCode -notin @(0, 3010)) {
    throw "WebView2 Runtime installer failed with exit code $($install.ExitCode)"
  }
  $runtime = Get-ItemProperty -Path $registryPath -Name pv -ErrorAction SilentlyContinue
  $version = $runtime.pv
}
if ([string]::IsNullOrWhiteSpace($version)) {
  throw 'WebView2 Runtime was not found after installation.'
}
Write-Host "WebView2 Runtime version: $version"
