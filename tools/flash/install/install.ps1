# ferros-flash installer for Windows (PowerShell), the same shape as Photon's.
# It downloads the installer window (ferros-flash-gui.exe), checks its SHA-256
# against the one publish.sh wrote into this script, installs it for this user
# only (no administrator), and opens it. The window fetches the command line
# tool beside itself from the signed release, checked by BLAKE3, as it fetches
# everything else; PowerShell has SHA-256 built in and not BLAKE3, so the one
# check here, of the window itself, is SHA-256.
# Run it as a file, never thru Invoke-Expression (docs/FLASHER.md "The first
# Windows test"): in PowerShell,
#   irm __BASE__/install.ps1 -OutFile $env:TEMP\ferros-install.ps1
#   powershell -ExecutionPolicy Bypass -File $env:TEMP\ferros-install.ps1
# Every line here stays under 100 characters.

$ErrorActionPreference = "Stop"
# PowerShell's own download progress bar makes Invoke-WebRequest several times
# slower on Windows PowerShell 5.1; the download is a second or two without it.
$ProgressPreference = "SilentlyContinue"
# One line of words in one colour.
function Say([string]$text, [string]$colour = "White") {
    Write-Host $text -ForegroundColor $colour
}
trap {
    Write-Host ""
    Say "ERROR: $_" Red
    Say "Press Enter to exit..." Yellow
    Read-Host
    exit 1
}

Say "ferros-flash installer" Cyan

$arch = $env:PROCESSOR_ARCHITECTURE
if ($arch -ne "AMD64") {
    Say "This first build is for 64-bit Intel and AMD Windows only." Red
    Say "This computer is $arch." Red
    exit 1
}

# Written by tools/flash/publish.sh: the host and the window's SHA-256.
$base = "__BASE__"
$expectedGuiHash = "__SHA256_GUI_WINDOWS_X86_64__"
if ($expectedGuiHash -notmatch "^[0-9A-F]{64}$") {
    Say "This copy of the installer was not published: nothing installed." Red
    exit 1
}

$installDir = "$env:LOCALAPPDATA\Programs\ferros-flash"
New-Item -ItemType Directory -Path $installDir -Force | Out-Null

# The window: downloaded and checked against its published hash.
$exe = "$installDir\ferros-flash-gui.exe"
Say "Downloading..." Yellow
Invoke-WebRequest -UseBasicParsing -Uri "$base/ferros-flash-gui-windows-x86_64.exe" -OutFile $exe
$actual = (Get-FileHash $exe -Algorithm SHA256).Hash
if ($actual -ne $expectedGuiHash) {
    Say "The download is not the published installer." Red
    Say "  expected $expectedGuiHash" Red
    Say "  got      $actual" Red
    Remove-Item $exe -ErrorAction SilentlyContinue
    exit 1
}
Say "Checked: the published installer." Green

$userPath = [Environment]::GetEnvironmentVariable("Path", "User")
if ($userPath -notlike "*$installDir*") {
    [Environment]::SetEnvironmentVariable("Path", "$userPath;$installDir", "User")
    $env:Path += ";$installDir"
}

Say "Installed to $installDir" Green
Say "Windows may warn that it is from an unknown publisher: it is not code-signed yet." Yellow
Say "Opening the installer window." Cyan
Start-Process $exe
