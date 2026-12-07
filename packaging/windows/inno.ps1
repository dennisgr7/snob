<#
.SYNOPSIS
    Unpacks the pinned Inno Setup and prints where its compiler is.

.DESCRIPTION
    packaging/windows/inno.ps1 -Into <directory>

    Downloads the release packaging/windows/inno.env names, refuses it unless
    its SHA-256 is the one written there, and installs it into <directory>
    in Inno Setup's portable mode: no uninstaller, no entry in the list of
    installed programs, no Start menu folder, no file association, and no
    administrator rights. Prints the path of ISCC.exe, which
    packaging/package.sh takes as $ISCC.
#>

param(
    [Parameter(Mandatory)] [string] $Into
)

$ErrorActionPreference = 'Stop'

$pinned = @{}
foreach ($line in Get-Content (Join-Path $PSScriptRoot 'inno.env')) {
    if ($line -match '^([A-Z0-9_]+)=(.+)$') { $pinned[$Matches[1]] = $Matches[2] }
}
foreach ($name in 'INNO_VERSION', 'INNO_URL', 'INNO_SHA256') {
    if (-not $pinned[$name]) { throw "inno.env must set $name" }
}

$work = Join-Path ([System.IO.Path]::GetTempPath()) "snob-inno-$([System.Guid]::NewGuid())"
New-Item -ItemType Directory $work | Out-Null
try {
    $setup = Join-Path $work "innosetup-$($pinned.INNO_VERSION).exe"
    Invoke-WebRequest -UseBasicParsing $pinned.INNO_URL -OutFile $setup
    $actual = (Get-FileHash -Algorithm SHA256 $setup).Hash.ToLowerInvariant()
    if ($actual -ne $pinned.INNO_SHA256) {
        throw "Inno Setup $($pinned.INNO_VERSION) has SHA-256 $actual, inno.env says $($pinned.INNO_SHA256)"
    }

    $arguments = @(
        '/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART', '/SP-',
        '/CURRENTUSER', '/PORTABLE=1', '/NOICONS', "/DIR=`"$Into`""
    )
    $run = Start-Process -FilePath $setup -ArgumentList $arguments -Wait -PassThru
    if ($run.ExitCode -ne 0) { throw "Inno Setup's installer failed ($($run.ExitCode))" }
}
finally {
    Remove-Item -Recurse -Force $work -ErrorAction SilentlyContinue
}

$iscc = Join-Path $Into 'ISCC.exe'
if (-not (Test-Path $iscc)) { throw "no ISCC.exe in $Into" }
$iscc
