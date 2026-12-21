# What package.ps1 does, step by step (after wihaister's packaging and
# lwa_fm's). Paths: the release build goes to target\windows-package (its own
# target folder: the static C runtime changes every crate's flags), the
# installers to dist\windows.

$script:DomovoiRepo = (Resolve-Path (Join-Path $PSScriptRoot "..\..")).Path
$script:DomovoiWork = Join-Path $script:DomovoiRepo "target\windows-package"
$script:DomovoiRelease = Join-Path $script:DomovoiWork "release"
$script:DomovoiDist = Join-Path $script:DomovoiRepo "dist\windows"

function Invoke-DomovoiChecked([string]$What, [scriptblock]$Command) {
    & $Command
    if ($LASTEXITCODE -ne 0) { throw "$What failed with exit code $LASTEXITCODE" }
}

function Reset-DomovoiDirectory([string]$Path) {
    # Only ever this script's own folders, under target\windows-package.
    if (-not $Path.StartsWith($script:DomovoiWork, [StringComparison]::OrdinalIgnoreCase)) {
        throw "Refusing to clear ${Path}: it is outside $script:DomovoiWork"
    }
    if (Test-Path -LiteralPath $Path) { Remove-Item -LiteralPath $Path -Recurse -Force }
    New-Item -ItemType Directory -Path $Path -Force | Out-Null
}

# The workspace version (Cargo.toml [workspace.package]); DOMOVOI_RELEASE_VERSION overrides it.
function Get-DomovoiVersion {
    $version = $env:DOMOVOI_RELEASE_VERSION
    if ([string]::IsNullOrWhiteSpace($version)) {
        $manifest = Get-Content -Raw (Join-Path $script:DomovoiRepo "Cargo.toml")
        if ($manifest -notmatch '(?ms)^\[workspace\.package\][^\[]*?^version\s*=\s*"([^"]+)"') { throw "No workspace version in Cargo.toml" }
        $version = $Matches[1]
    }
    if ($version -notmatch '^\d+\.\d+\.\d+$') { throw "The installer version must be x.y.z, not '$version'" }
    return $version
}

# Raven's library with the C runtime linked in: the released one
# (tools/raven/sdk.sh) uses the runtime's DLLs, which Windows doesn't bring.
# Built from the source cargo has for the bindings, so both are one revision.
function Build-DomovoiRavenLibrary {
    if ($null -eq (Get-Command cmake -ErrorAction SilentlyContinue)) { throw "cmake not found: install CMake, or run this in a Visual Studio developer shell" }
    Push-Location $script:DomovoiRepo
    try {
        $metadata = cargo metadata --format-version 1 --locked --features domovoi-raven/raven-ui
        if ($LASTEXITCODE -ne 0) { throw "cargo metadata failed with exit code $LASTEXITCODE" }
    } finally { Pop-Location }
    # -AsHashtable: cargo metadata's JSON has keys differing only by case
    # (objc2-io-kit's features include both `USB` and `usb`), which the
    # default PSCustomObject conversion refuses.
    $bindings = @(($metadata | ConvertFrom-Json -AsHashtable)['packages'] | Where-Object { $_['name'] -eq "raven-gui" })
    if ($bindings.Count -ne 1) { throw "Expected one raven-gui package, found $($bindings.Count)" }
    # <source>\bindings\rust\Cargo.toml
    $source = Split-Path (Split-Path (Split-Path $bindings[0]['manifest_path']))
    $build = Join-Path $script:DomovoiWork "raven-build"
    $sdk = Join-Path $script:DomovoiWork "raven"
    Write-Host "==> Building Raven's library (static C runtime)"
    # Out-Host: what cmake prints is not what this function returns.
    Invoke-DomovoiChecked "Configuring Raven" {
        cmake -S $source -B $build -A x64 -DRAVEN_BUILD_SHARED=OFF -DRAVEN_BUILD_TESTS=OFF -DRAVEN_BUILD_EXAMPLES=OFF -DRAVEN_BUILD_TOOLS=OFF -DRAVEN_MSVC_STATIC_RUNTIME=ON | Out-Host
    }
    Invoke-DomovoiChecked "Building Raven" { cmake --build $build --config Release --parallel | Out-Host }
    Invoke-DomovoiChecked "Installing Raven" { cmake --install $build --config Release --prefix $sdk | Out-Host }
    $lib = Join-Path $sdk "lib"
    if (-not (Test-Path -LiteralPath (Join-Path $lib "raven.lib") -PathType Leaf)) { throw "The Raven build has no raven.lib in $lib" }
    return $lib
}

function Invoke-DomovoiReleaseBuild([string[]]$Packages) {
    Write-Host "==> Building $($Packages -join ', ') (x64 release, static C runtime)"
    if ($Packages -contains "domovoi-raven") {
        $env:RAVEN_LIB_DIR = Build-DomovoiRavenLibrary
        $env:RAVEN_STATIC = "1"
    }
    $saved = @{ RUSTFLAGS = $env:RUSTFLAGS; RUSTC_WRAPPER = $env:RUSTC_WRAPPER }
    $env:RUSTFLAGS = "-C target-feature=+crt-static"
    # sccache can pass the Windows command-line limit on the big links.
    $env:RUSTC_WRAPPER = ""
    try {
        Push-Location $script:DomovoiRepo
        $cargoArgs = @("build", "--locked", "--release", "--target-dir", $script:DomovoiWork)
        foreach ($p in $Packages) { $cargoArgs += @("--package", $p) }
        # Without its feature cargo leaves the app's executable out, quietly.
        if ($Packages -contains "domovoi-raven") { $cargoArgs += @("--features", "domovoi-raven/raven-ui") }
        Invoke-DomovoiChecked "The release build" { cargo @cargoArgs }
    } finally {
        Pop-Location
        $env:RUSTFLAGS = $saved.RUSTFLAGS
        $env:RUSTC_WRAPPER = $saved.RUSTC_WRAPPER
    }
}

# The image names none of `Names` (the DLLs a static C runtime does without).
function Assert-DomovoiNoReference([string]$Path, [string[]]$Names) {
    $image = [Text.Encoding]::ASCII.GetString([IO.File]::ReadAllBytes($Path))
    foreach ($name in $Names) {
        if ($image.IndexOf($name, [StringComparison]::OrdinalIgnoreCase) -ge 0) { throw "$(Split-Path -Leaf $Path) needs $name" }
    }
}

function Test-DomovoiSigning { -not [string]::IsNullOrWhiteSpace($env:DOMOVOI_SIGN_CERT_THUMBPRINT) }

function Invoke-DomovoiSign([string]$Path) {
    $signtool = Get-Command signtool.exe -ErrorAction SilentlyContinue
    if ($null -eq $signtool) {
        $kit = Get-ChildItem "${env:ProgramFiles(x86)}\Windows Kits\10\bin\*\x64\signtool.exe" -ErrorAction SilentlyContinue | Sort-Object FullName | Select-Object -Last 1
        if ($null -eq $kit) { throw "signtool.exe not found: install the Windows SDK's signing tools" }
        $signtool = $kit.FullName
    } else { $signtool = $signtool.Source }
    $signArgs = @("sign", "/fd", "SHA256", "/sha1", $env:DOMOVOI_SIGN_CERT_THUMBPRINT)
    if (-not [string]::IsNullOrWhiteSpace($env:DOMOVOI_SIGN_TIMESTAMP_URL)) { $signArgs += @("/tr", $env:DOMOVOI_SIGN_TIMESTAMP_URL, "/td", "SHA256") }
    Invoke-DomovoiChecked "signtool for $Path" { & $signtool @signArgs $Path }
}

# The pinned WiX (`dotnet tool restore`), never one on PATH: CI builds with it.
function Invoke-DomovoiWix([string[]]$WixArgs) {
    Push-Location $script:DomovoiWork
    try {
        Invoke-DomovoiChecked "wix $($WixArgs[0])" { dotnet tool run wix -- @WixArgs }
    } finally { Pop-Location }
}

function New-DomovoiMsi([string]$Msi, [string]$Flavor, [string]$Version, [string]$BinDir, [string]$IconFile) {
    Write-Host "==> Building $(Split-Path -Leaf $Msi)"
    New-Item -ItemType Directory -Path $script:DomovoiWork -Force | Out-Null
    # The UI and util extensions of the same WiX, kept under target (`.wix`).
    $wixVersion = ((& dotnet tool run wix -- --version) -join ' ') -replace '^(\d+\.\d+\.\d+).*', '$1'
    Invoke-DomovoiWix @("extension", "add", "WixToolset.UI.wixext/$wixVersion", "WixToolset.Util.wixext/$wixVersion")
    Remove-Item -LiteralPath $Msi -Force -ErrorAction SilentlyContinue
    Invoke-DomovoiWix @("build", (Join-Path $PSScriptRoot "domovoi.wxs"), "-o", $Msi, "-arch", "x64",
        "-ext", "WixToolset.UI.wixext", "-ext", "WixToolset.Util.wixext",
        "-d", "Version=$Version", "-d", "Flavor=$Flavor", "-d", "BinDir=$BinDir", "-d", "IconFile=$IconFile")
    # WiX takes each file's language from its version resource, and validation
    # fails on one the installer doesn't know. Nothing is installed by
    # language: every file is neutral.
    $installer = New-Object -ComObject WindowsInstaller.Installer
    $database = $installer.OpenDatabase($Msi, 1)
    try {
        $view = $database.OpenView('UPDATE `File` SET `Language` = 0')
        try { $view.Execute() | Out-Null } finally { $view.Close() | Out-Null; [void][Runtime.InteropServices.Marshal]::ReleaseComObject($view) }
        $database.Commit()
    } finally {
        [void][Runtime.InteropServices.Marshal]::ReleaseComObject($database)
        [void][Runtime.InteropServices.Marshal]::ReleaseComObject($installer)
    }
    # ICE61, ICE40: same-version upgrades and REINSTALLMODE are meant.
    # ICE38, ICE64, ICE91: a per-user install into the profile, on purpose.
    Invoke-DomovoiWix @("msi", "validate", "-sice", "ICE61", "-sice", "ICE40", "-sice", "ICE38", "-sice", "ICE64", "-sice", "ICE91", $Msi)
}

# The MSI unpacked as an administrator would (`msiexec /a`): the folder with the programs.
function Expand-DomovoiMsi([string]$Msi, [string]$Into) {
    Reset-DomovoiDirectory $Into
    $unpack = Start-Process msiexec.exe -ArgumentList "/a `"$Msi`" /qn TARGETDIR=`"$Into`"" -Wait -PassThru
    if ($unpack.ExitCode -ne 0) { throw "Unpacking $Msi failed with exit code $($unpack.ExitCode)" }
    $exe = Get-ChildItem -LiteralPath $Into -Recurse -Filter domovoi-server.exe | Select-Object -First 1
    if ($null -eq $exe) { throw "The unpacked $Msi has no domovoi-server.exe" }
    return $exe.DirectoryName
}

function Test-DomovoiServerRuns([string]$Folder) {
    Write-Host "==> Starting the unpacked server"
    $out = & (Join-Path $Folder "domovoi-server.exe") --version
    if ($LASTEXITCODE -ne 0 -or -not ($out -join ' ')) { throw "The unpacked domovoi-server.exe did not say its version" }
    Write-Host "    $($out -join ' ')"
}

# Being alive proves little: a UI thread stuck in startup leaves a process with no window.
function Test-DomovoiClientOpens([string]$Folder) {
    Write-Host "==> Starting the unpacked app"
    # The app draws with Vulkan, which comes with a graphics driver. A build
    # machine may have none (GitHub's runners).
    if (-not (Test-Path -LiteralPath (Join-Path $env:SystemRoot "System32\vulkan-1.dll"))) {
        Write-Warning "This machine has no Vulkan driver: the app was not started. Start it once on a PC with a graphics driver."
        return
    }
    if (-not ('DomovoiWindowProbe' -as [type])) {
        Add-Type @'
using System;
using System.Runtime.InteropServices;
using System.Text;
public static class DomovoiWindowProbe {
    delegate bool EnumProc(IntPtr window, IntPtr data);
    [DllImport("user32.dll")] static extern bool EnumWindows(EnumProc callback, IntPtr data);
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr window, out uint process);
    [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr window);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetClassName(IntPtr window, StringBuilder name, int length);
    public static bool HasWindow(uint process) {
        bool found = false;
        EnumWindows((window, data) => {
            uint owner; GetWindowThreadProcessId(window, out owner);
            if (owner == process && IsWindowVisible(window)) {
                var name = new StringBuilder(256); GetClassName(window, name, 256);
                if (name.ToString() == "Raven_Window") { found = true; return false; }
            }
            return true;
        }, IntPtr.Zero);
        return found;
    }
}
'@
    }
    # Its own data folder and memory-only secrets: the user's are not touched.
    $data = Join-Path $script:DomovoiWork "smoke-data"
    Reset-DomovoiDirectory $data
    # Nor does the unpacked copy register domovoi:// or its app id with Windows.
    $saved = @{ DOMOVOI_DATA = $env:DOMOVOI_DATA; DOMOVOI_STORE = $env:DOMOVOI_STORE; DOMOVOI_NO_REGISTER = $env:DOMOVOI_NO_REGISTER }
    $env:DOMOVOI_DATA = $data
    $env:DOMOVOI_STORE = "memory"
    $env:DOMOVOI_NO_REGISTER = "1"
    $said = Join-Path $data "stderr.txt"
    try {
        $app = Start-Process -FilePath (Join-Path $Folder "domovoi-raven.exe") -WorkingDirectory $Folder -PassThru -RedirectStandardError $said
    } finally {
        $env:DOMOVOI_DATA = $saved.DOMOVOI_DATA
        $env:DOMOVOI_STORE = $saved.DOMOVOI_STORE
        $env:DOMOVOI_NO_REGISTER = $saved.DOMOVOI_NO_REGISTER
    }
    try {
        $deadline = (Get-Date).AddSeconds(30)
        while (-not [DomovoiWindowProbe]::HasWindow([uint32]$app.Id)) {
            if ($app.HasExited) { throw "The unpacked app ended while starting, with code $($app.ExitCode): $(Get-Content -Raw -LiteralPath $said -ErrorAction SilentlyContinue)" }
            if ((Get-Date) -gt $deadline) { throw "The unpacked app opened no window within 30 seconds: $(Get-Content -Raw -LiteralPath $said -ErrorAction SilentlyContinue)" }
            Start-Sleep -Milliseconds 250
        }
        if ($app.WaitForExit(3000)) { throw "The unpacked app ended after opening its window, with code $($app.ExitCode)" }
        Write-Host "    its window is open"
    } finally {
        if (-not $app.HasExited) { Stop-Process -Id $app.Id -Force; $app.WaitForExit() }
    }
}

function Write-DomovoiSums([string[]]$Files) {
    $sums = Join-Path $script:DomovoiDist "SHA256SUMS"
    $lines = foreach ($f in $Files) { "$((Get-FileHash -LiteralPath $f -Algorithm SHA256).Hash.ToLowerInvariant())  $(Split-Path -Leaf $f)" }
    Set-Content -LiteralPath $sums -Value $lines -Encoding ascii
    Write-Host "==> $sums"
}
