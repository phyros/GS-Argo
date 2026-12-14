param(
    [switch]$Release
)

$ErrorActionPreference = "Stop"
$env:PATH = "$env:USERPROFILE\.cargo\bin;$env:PATH"

$sdk = if ($env:ANDROID_HOME) { $env:ANDROID_HOME } else { "C:\Tools\Android\Sdk" }
$ndkDir = Get-ChildItem "$sdk\ndk" -Directory | Sort-Object Name -Descending | Select-Object -First 1
if (-not $ndkDir) { throw "No Android NDK installed under $sdk\ndk" }
$env:ANDROID_NDK_HOME = $ndkDir.FullName

Write-Host "Using NDK: $env:ANDROID_NDK_HOME"
cargo ndk -t arm64-v8a -t armeabi-v7a -t x86_64 --platform 26 -o apps/android/app/src/main/jniLibs build --release -p argo-ffi
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

cargo build -p argo-ffi
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

cargo run -p argo-ffi --bin uniffi-bindgen -- generate --library target/debug/argo_ffi.dll --language kotlin --out-dir apps/android/app/src/main/java
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

Push-Location apps/android
try {
    if ($Release) {
        .\gradlew.bat assembleRelease
    } else {
        .\gradlew.bat assembleDebug
    }
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
} finally {
    Pop-Location
}
