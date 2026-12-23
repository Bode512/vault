$ErrorActionPreference = 'Stop'
$repoRoot = (Resolve-Path (Join-Path $PSScriptRoot '..\..')).Path
$appRoot = Join-Path $repoRoot 'app'
$buildRoot = Join-Path $appRoot 'build\menta-vault'
$payloadDir = Join-Path $buildRoot 'payload'
$resultDir = Join-Path $buildRoot 'installer'
$releaseDir = Join-Path $appRoot 'build\windows\x64\runner\Release'

Push-Location $appRoot
try {
  & fvm flutter build windows
  if ($LASTEXITCODE -ne 0) {
    throw "Flutter Windows build failed with exit code $LASTEXITCODE"
  }
}
finally {
  Pop-Location
}

if (-not (Test-Path $releaseDir)) {
  throw "Windows release output was not created: $releaseDir"
}
if (Test-Path $payloadDir) {
  Remove-Item -LiteralPath $payloadDir -Recurse -Force
}
New-Item -ItemType Directory -Force -Path $payloadDir, $resultDir | Out-Null
Copy-Item -Path (Join-Path $releaseDir '*') -Destination $payloadDir -Recurse

$innoCompiler = (Get-Command iscc.exe -ErrorAction SilentlyContinue).Source
if (-not $innoCompiler) {
  $innoCandidates = @(
    (Join-Path $env:ProgramFiles 'Inno Setup 7\ISCC.exe'),
    (Join-Path $env:ProgramFiles 'Inno Setup 6\ISCC.exe'),
    (Join-Path ${env:ProgramFiles(x86)} 'Inno Setup 7\ISCC.exe'),
    (Join-Path ${env:ProgramFiles(x86)} 'Inno Setup 6\ISCC.exe')
  )
  foreach ($candidate in $innoCandidates) {
    if (Test-Path -LiteralPath $candidate) {
      $innoCompiler = $candidate
      break
    }
  }
}
if (-not $innoCompiler) {
  throw 'Inno Setup is required to package the Windows build as an installer (.exe).'
}
& $innoCompiler "/DPayloadDir=$payloadDir" "/DResultDir=$resultDir" /DSkipSignTool (Join-Path $repoRoot 'support\scripts\compile_windows_exe-inno.iss')
if ($LASTEXITCODE -ne 0) {
  throw "Inno Setup failed with exit code $LASTEXITCODE"
}

Write-Output "Generated Windows installer: $resultDir\menta-vault-setup.exe"
