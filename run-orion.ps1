# Opens the latest Orion/Quartz test image in a visible QEMU window.
# Double-click run-orion.cmd, or run: .\run-orion.cmd [-Rebuild] [-Memory 4096] [-Case USER-C2]
# The disk image is opened read-only, firmware variable writes are discarded, and there is no network.
param(
    [string]$Case = 'USER-F4',
    [int]$Memory = 1024,
    [switch]$Rebuild,
    [string]$QemuDir = 'C:\Program Files\qemu'
)
$ErrorActionPreference = 'Stop'
Set-Location -LiteralPath $PSScriptRoot

# Newest run of this case that still has both its disk image and firmware variables.
function Get-LatestRun {
    $dir = Join-Path $PSScriptRoot "out\runs\$Case"
    if (-not (Test-Path -LiteralPath $dir)) { return $null }
    Get-ChildItem -LiteralPath $dir -Directory |
        Where-Object {
            (Test-Path -LiteralPath (Join-Path $_.FullName 'disks\live.img')) -and
            (Test-Path -LiteralPath (Join-Path $_.FullName 'vars\vars.fd'))
        } |
        Sort-Object Name |
        Select-Object -Last 1
}

# QEMU reads a comma as an option separator, so a literal comma in a path is doubled.
function Format-QemuPath([string]$Path) { $Path.Replace(',', ',,') }

$exe = Join-Path $QemuDir 'qemu-system-x86_64.exe'
$code = Join-Path $QemuDir 'share\edk2-x86_64-code.fd'
foreach ($file in $exe, $code) {
    if (-not (Test-Path -LiteralPath $file)) {
        Write-Host "Missing: $file" -ForegroundColor Red
        exit 1
    }
}

$run = Get-LatestRun
if ($Rebuild -or -not $run) {
    Write-Host "Building and testing $Case (QEMU stays hidden for this part)..." -ForegroundColor Cyan
    & cargo xtask test-boot --arch x86_64 --case $Case
    if ($LASTEXITCODE -ne 0) {
        Write-Host "$Case did not pass (exit code $LASTEXITCODE). Not opening a window." -ForegroundColor Red
        exit $LASTEXITCODE
    }
    $run = Get-LatestRun
    if (-not $run) {
        Write-Host "No disk image found under out\runs\$Case." -ForegroundColor Red
        exit 1
    }
}

$vars = Join-Path $run.FullName 'vars\vars.fd'
$disk = Join-Path $run.FullName 'disks\live.img'
Write-Host "Case:   $Case"
Write-Host "Image:  $disk"
Write-Host "Built:  $((Get-Item -LiteralPath $disk).LastWriteTime)   (use -Rebuild after changing code)"
Write-Host "Memory: $Memory MiB"
Write-Host "The kernel runs its checks and then halts. Close the QEMU window to finish." -ForegroundColor Cyan
Write-Host ''

$qemuArgs = @(
    '-name', 'Orion OS',
    '-machine', 'q35', '-cpu', 'max', '-accel', 'tcg',
    '-m', "$Memory", '-smp', '1', '-nic', 'none', '-no-reboot',
    '-serial', 'stdio',
    '-drive', "if=pflash,format=raw,unit=0,readonly=on,file=$(Format-QemuPath $code)",
    '-drive', "if=pflash,format=raw,unit=1,snapshot=on,file=$(Format-QemuPath $vars)",
    '-drive', "if=none,id=live,format=raw,readonly=on,file=$(Format-QemuPath $disk)",
    '-device', 'virtio-blk-pci,drive=live'
)
& $exe @qemuArgs
exit $LASTEXITCODE
