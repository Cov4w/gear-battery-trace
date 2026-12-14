$ErrorActionPreference = "Stop"

Write-Host "==> gear-battery-trace Windows 환경 설정을 시작합니다..." -ForegroundColor Cyan

# 1. Rust(rustup) 설치 확인
if (-not (Get-Command cargo -ErrorAction SilentlyContinue)) {
    Write-Host "==> Rust(rustup)가 설치되어 있지 않습니다." -ForegroundColor Yellow
    if (Get-Command winget -ErrorAction SilentlyContinue) {
        Write-Host "==> winget으로 Rustup을 설치합니다..." -ForegroundColor Cyan
        winget install -e --id Rustlang.Rustup --accept-package-agreements --accept-source-agreements
        $env:Path = "$env:USERPROFILE\.cargo\bin;$env:Path"
        if (-not (Get-Command cargo -ErrorAction SilentlyContinue)) {
            Write-Host "[안내] Rustup 설치 완료 후 PowerShell을 새로 열어 이 스크립트를 한 번 더 실행해 주세요." -ForegroundColor Yellow
            exit 0
        }
    } else {
        Write-Host "https://rustup.rs 에서 rustup-init.exe를 다운로드해 설치한 뒤 다시 실행해 주세요." -ForegroundColor Red
        exit 1
    }
}

Write-Host "==> Rust 버전: $(rustc --version)" -ForegroundColor Green

# 2. MSVC 빌드 도구 안내
if (-not (Get-Command cl.exe -ErrorAction SilentlyContinue)) {
    Write-Host "[안내] MSVC C++ 빌드 도구가 PATH에 없습니다." -ForegroundColor Yellow
    Write-Host "       빌드 시 링크 오류가 발생하면 Visual Studio Build Tools(C++ 데스크톱 개발)를 설치해 주세요:" -ForegroundColor Yellow
    Write-Host "       winget install -e --id Microsoft.VisualStudio.2022.BuildTools" -ForegroundColor Yellow
}

# 3. Cargo 크레이트 의존성 일괄 다운로드
$ProjectRoot = Split-Path -Parent $PSScriptRoot
Set-Location $ProjectRoot

Write-Host "==> Cargo 의존성 다운로드 중..." -ForegroundColor Cyan
cargo fetch

Write-Host "==> 모든 의존성 설치가 완료되었습니다!" -ForegroundColor Green
Write-Host "    실행: cargo run"
Write-Host "    릴리즈 빌드: cargo build --release"
