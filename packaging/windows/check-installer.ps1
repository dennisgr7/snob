param(
    [Parameter(Mandatory)] [string] $Setup,
    [Parameter(Mandatory)] [string] $Version
)

$ErrorActionPreference = 'Stop'

if ($env:GITHUB_ACTIONS -ne 'true') {
    throw 'this installs snob for the user running it; it runs on GitHub Actions alone'
}

$Setup = (Resolve-Path $Setup).Path
$app = Join-Path $env:LOCALAPPDATA 'Programs\snob'
$uninstall = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\dev.dennisgr7.snob_is1'
$run = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run'
$approved = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run'
$identity = 'dev.dennisgr7.snob'
$shortcut = Join-Path ([Environment]::GetFolderPath('Programs')) 'snob.lnk'
$desktop = Join-Path ([Environment]::GetFolderPath('Desktop')) 'snob.lnk'
$logs = Join-Path $env:RUNNER_TEMP 'snob-installer-logs'
New-Item -ItemType Directory -Force $logs | Out-Null

function Assert-That([bool] $holds, [string] $what) {
    if (-not $holds) { throw "installer check: $what" }
    Write-Host "ok: $what"
}

function Get-UserPath {
    $key = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey('Environment')
    try {
        $value = $key.GetValue('Path', '', [Microsoft.Win32.RegistryValueOptions]::DoNotExpandEnvironmentNames)
        @(([string] $value).Split(';') | Where-Object { $_ -ne '' })
    }
    finally { $key.Close() }
}

function Invoke-Quietly([string] $program, [string[]] $arguments) {
    $process = Start-Process -FilePath $program -ArgumentList $arguments -PassThru
    $null = $process.Handle
    if (-not $process.WaitForExit(600000)) {
        $process.Kill()
        throw "$program did not finish in ten minutes"
    }
    $process.ExitCode
}

function Install([string] $log, [string[]] $more = @()) {
    $code = Invoke-Quietly $Setup (@(
        '/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART', '/SP-', "/LOG=`"$(Join-Path $logs $log)`""
    ) + $more)
    Assert-That ($code -eq 0) "the installer exits 0 (${log}: $code)"
}

function Start-Holding {
    $start = [System.Diagnostics.ProcessStartInfo]::new((Join-Path $app 'ffmpeg.exe'))
    foreach ($argument in '-hide_banner', '-loglevel', 'error', '-i', 'pipe:0', '-f', 'rawvideo', 'pipe:1') {
        $start.ArgumentList.Add($argument)
    }
    $start.UseShellExecute = $false
    $start.RedirectStandardInput = $true
    $start.RedirectStandardOutput = $true
    $start.CreateNoWindow = $true
    $process = [System.Diagnostics.Process]::Start($start)
    Start-Sleep -Seconds 2
    Assert-That (-not $process.HasExited) 'a copy of ffmpeg runs from the install'
    $process
}

function Wait-Gone([System.Diagnostics.Process] $process, [string] $what) {
    $gone = $process.WaitForExit(30000)
    if (-not $gone) { $process.Kill() }
    Assert-That $gone $what
}

Assert-That (-not (Test-Path $app)) "nothing is installed at $app before"

Install 'install.log'
foreach ($file in 'snob.exe', 'snob-desktop.exe', 'ffmpeg.exe', 'LICENSE', 'README.md', 'COPYING.LGPLv2.1', 'FFMPEG-SOURCE.txt') {
    Assert-That (Test-Path (Join-Path $app $file)) "$file is installed"
}
$said = & (Join-Path $app 'snob.exe') --version
Assert-That ($said -match [regex]::Escape($Version)) "snob --version says $Version ($said)"
$entry = Get-ItemProperty $uninstall
Assert-That ($entry.DisplayVersion -eq $Version) "the uninstall entry says $Version ($($entry.DisplayVersion))"
Assert-That (Test-Path $shortcut) 'the Start menu has snob'
Assert-That ((Get-UserPath) -contains $app) 'the PATH has the install'
Assert-That (-not (Test-Path $desktop)) 'the desktop has no shortcut by default'
Assert-That ($null -eq (Get-ItemProperty $run -Name $identity -ErrorAction SilentlyContinue)) 'snob does not start with Windows by default'

$holding = Start-Holding
Install 'upgrade.log'
Wait-Gone $holding 'the installer closed the running copy'
Assert-That (@(Get-UserPath | Where-Object { $_ -eq $app }).Count -eq 1) 'the PATH has the install once'
Assert-That ((Get-ItemProperty $uninstall).DisplayVersion -eq $Version) 'there is still one uninstall entry'

New-ItemProperty -Force -Path $run -Name $identity -Value "`"$(Join-Path $app 'snob-desktop.exe')`" --background" | Out-Null
New-Item -Force -Path $approved -ErrorAction SilentlyContinue | Out-Null
New-ItemProperty -Force -Path $approved -Name $identity -PropertyType Binary -Value ([byte[]] (2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0)) | Out-Null

$holding = Start-Holding
$code = Invoke-Quietly (Join-Path $app 'unins000.exe') @('/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART')
Assert-That ($code -eq 0) "the uninstaller exits 0 ($code)"
Wait-Gone $holding 'the uninstaller stopped the running copy'
$deadline = (Get-Date).AddSeconds(60)
while ((Test-Path $app) -and (Get-Date) -lt $deadline) { Start-Sleep -Seconds 1 }
Assert-That (-not (Test-Path $app)) 'the install directory is gone'
Assert-That (-not (Test-Path $uninstall)) 'the uninstall entry is gone'
Assert-That (-not (Test-Path $shortcut)) 'the Start menu entry is gone'
Assert-That (-not ((Get-UserPath) -contains $app)) 'the PATH no longer has the install'
Assert-That ($null -eq (Get-ItemProperty $run -Name $identity -ErrorAction SilentlyContinue)) 'the Run value is gone'
Assert-That ($null -eq (Get-ItemProperty $approved -Name $identity -ErrorAction SilentlyContinue)) 'its Task Manager mark is gone'

function Uninstall-Snob {
    $code = Invoke-Quietly (Join-Path $app 'unins000.exe') @('/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART')
    Assert-That ($code -eq 0) "the uninstaller exits 0 ($code)"
    $deadline = (Get-Date).AddSeconds(60)
    while ((Test-Path $app) -and (Get-Date) -lt $deadline) { Start-Sleep -Seconds 1 }
    Assert-That (-not (Test-Path $app)) 'the install directory is gone'
}

Install 'cli-only.log' @('/TASKS="path"')
Assert-That (Test-Path (Join-Path $app 'snob.exe')) 'the command line alone installs snob.exe'
Assert-That (Test-Path (Join-Path $app 'ffmpeg.exe')) 'the command line alone installs ffmpeg.exe'
Assert-That (-not (Test-Path (Join-Path $app 'snob-desktop.exe'))) 'the command line alone leaves the app out'
Assert-That (-not (Test-Path $shortcut)) 'the command line alone has no Start menu entry'
Assert-That ((Get-UserPath) -contains $app) 'the command line alone is on the PATH'
Install 'cli-only-upgrade.log'
Assert-That (-not (Test-Path (Join-Path $app 'snob-desktop.exe'))) 'an upgrade of the command line alone still leaves the app out'
Uninstall-Snob

Install 'everything.log' @('/TASKS="app,app\desktopicon,app\startwithwindows,path"')
Assert-That (Test-Path $desktop) 'the desktop shortcut is made when asked for'
$command = (Get-ItemProperty $run -Name $identity -ErrorAction SilentlyContinue).$identity
Assert-That ($command -eq "`"$(Join-Path $app 'snob-desktop.exe')`" --background") "snob starts with Windows when asked to ($command)"
Remove-Item $desktop
Remove-ItemProperty -Path $run -Name $identity
Install 'everything-upgrade.log'
Assert-That (-not (Test-Path $desktop)) 'an upgrade does not bring back a desktop shortcut the person removed'
Assert-That ($null -eq (Get-ItemProperty $run -Name $identity -ErrorAction SilentlyContinue)) 'an upgrade does not turn starting with Windows back on'
Assert-That (Test-Path (Join-Path $app 'snob-desktop.exe')) 'an upgrade keeps the app'
Uninstall-Snob
