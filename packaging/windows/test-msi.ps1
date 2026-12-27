# Installs, updates and removes Cadget with its MSI and looks at what is left.
# For a computer that may be messed up: .github/workflows/msi.yml runs it.
#   -Old: the MSI of 0.1.7, only for all users.  -New, -Newer: two later versions.
#   -AsUser: only what somebody without an administrator can do.
param(
    [string]$Old,
    [Parameter(Mandatory)][string]$New,
    [Parameter(Mandatory)][string]$Newer,
    [Parameter(Mandatory)][string]$Logs,
    [switch]$AsUser
)
$ErrorActionPreference = 'Stop'
$script:failed = 0
$script:run = 0

function Check($what, $is, $should) {
    if ("$is" -eq "$should") { Write-Output "  ok    $what" }
    else { Write-Output "  WRONG $what`: '$is' instead of '$should'"; $script:failed++ }
}

# Runs msiexec and gives its exit code, or 'hangs'.
function Msi($arguments) {
    $script:run++
    $log = Join-Path $Logs "$env:USERNAME-$($script:run).log"
    Write-Host "  msiexec $arguments"
    $p = Start-Process "$env:SystemRoot\System32\msiexec.exe" "$arguments /norestart /l*v `"$log`"" -PassThru
    $null = $p.Handle
    if (-not $p.WaitForExit(180000)) { $p.Kill(); return 'hangs' }
    return $p.ExitCode
}

# The entries under the installed programs, in HKLM or HKCU.
function Entries($root) {
    @(Get-ChildItem "$root`:\Software\Microsoft\Windows\CurrentVersion\Uninstall" -ErrorAction SilentlyContinue |
        Where-Object { $_.GetValue('DisplayName') -eq 'Cadget' })
}

function InPath($target) {
    @([Environment]::GetEnvironmentVariable('PATH', $target) -split ';' | Where-Object { $_ -like '*cadget*' }) -join ';'
}

function Installed($scope, $folder, $version) {
    $mine, $other, $target, $menu = if ($scope -eq 'user') {
        'HKCU', 'HKLM', 'User', $env:APPDATA
    } else { 'HKLM', 'HKCU', 'Machine', $env:ProgramData }
    $otherTarget = if ($scope -eq 'user') { 'Machine' } else { 'User' }
    # Only for an administrator who runs elevated, Windows lists it in HKLM all the same.
    $entries = if ($scope -eq 'user' -and -not $AsUser) { @(Entries $mine) + @(Entries $other) } else {
        Check 'no entry of the other kind' @(Entries $other).Count 0
        @(Entries $mine)
    }
    $entries = @($entries)
    Check "one entry for $scope" $entries.Count 1
    if ($entries.Count) { Check 'version' $entries[0].GetValue('DisplayVersion') $version }
    Check 'program' (Test-Path "$folder\bin\cadget.exe") $true
    Check 'PATH' (InPath $target).TrimEnd('\') "$folder\bin"
    Check 'other PATH' (InPath $otherTarget) ''
    Check 'file type' (Test-Path "$mine`:\Software\Classes\Cadget.Project") $true
    Check 'start menu' (Test-Path "$menu\Microsoft\Windows\Start Menu\Programs\Cadget.lnk") $true
    if ($version -ne '0.1.7') {
        $noted = (Get-ItemProperty "$mine`:\Software\Cadget" -ErrorAction SilentlyContinue).Folder
        Check 'noted folder' "$noted".TrimEnd('\') $folder
    }
}

function Remove-Cadget($folder) {
    foreach ($e in (Entries 'HKCU') + (Entries 'HKLM')) {
        Check 'uninstall' (Msi "/x $($e.PSChildName) /qn") 0
    }
    Check 'nothing installed' ((Entries 'HKCU').Count + (Entries 'HKLM').Count) 0
    Check 'folder gone' (Test-Path "$folder\bin") $false
    Check 'PATH clean' ((InPath 'User') + (InPath 'Machine')) ''
    foreach ($root in 'HKCU', 'HKLM') {
        Check "$root clean" ((Test-Path "$root`:\Software\Cadget") -or (Test-Path "$root`:\Software\Classes\Cadget.Project")) $false
    }
}

$mine = "$env:LOCALAPPDATA\Programs\Cadget"
$all = "$env:ProgramFiles\Cadget"

# /qr runs what comes before the first page, but shows no pages; /qn skips that too.
foreach ($ui in '/qn', '/qr') {
    Write-Output "Only for me, then an update ($ui)"
    Check 'install' (Msi "/i `"$New`" $ui") 0
    Installed 'user' $mine '0.1.8'
    Check 'update' (Msi "/i `"$Newer`" $ui") 0
    Installed 'user' $mine '0.1.9'
    Remove-Cadget $mine
}

Write-Output 'Only for me, own folder, updated as the app does it'
$own = "$env:LOCALAPPDATA\My Cadget"
Check 'install' (Msi "/i `"$New`" /qr APPLICATIONFOLDER=`"$own`"") 0
Installed 'user' $own '0.1.8'
Check 'update' (Msi "/i `"$Newer`" /qr APPLICATIONFOLDER=`"$own`" CADGETSCOPE=user") 0
Installed 'user' $own '0.1.9'
Remove-Cadget $own

if (-not $AsUser) {
    Write-Output 'For all users, then an update that is not told so'
    Check 'install' (Msi "/i `"$New`" /qn ALLUSERS=1") 0
    Installed 'machine' $all '0.1.8'
    Check 'update' (Msi "/i `"$Newer`" /qr") 0
    Installed 'machine' $all '0.1.9'
    Remove-Cadget $all

    foreach ($folder in $all, 'C:\Tools\My Cadget') {
        Write-Output "From 0.1.7 in $folder"
        foreach ($how in "", "APPLICATIONFOLDER=`"$folder`"", "APPLICATIONFOLDER=`"$folder`" ALLUSERS=1") {
            Write-Output " told: $how"
            Check 'install 0.1.7' (Msi "/i `"$Old`" /qn APPLICATIONFOLDER=`"$folder`"") 0
            Installed 'machine' $folder '0.1.7'
            Check 'update' (Msi "/i `"$New`" /qr $how") 0
            Installed 'machine' $folder '0.1.8'
            Remove-Cadget $folder
        }
    }

    Write-Output 'Over 0.1.7 without dialogs: refused unless told'
    Check 'install 0.1.7' (Msi "/i `"$Old`" /qn") 0
    Check 'refused' (Msi "/i `"$New`" /qn") 1603
    Installed 'machine' $all '0.1.7'
    Check 'update' (Msi "/i `"$New`" /qn ALLUSERS=1") 0
    Installed 'machine' $all '0.1.8'
    Remove-Cadget $all
}

Write-Output "$($script:failed) wrong"
exit [int]($script:failed -gt 0)
