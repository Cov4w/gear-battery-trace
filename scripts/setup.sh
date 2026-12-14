#!/usr/bin/env bash
set -euo pipefail

echo "==> gear-battery-trace 환경 설정을 시작합니다..."

OS="$(uname -s)"

# 1. OS별 시스템 의존성 설치
if [ "$OS" = "Darwin" ]; then
    echo "==> macOS 환경 감지"
    if ! xcode-select -p >/dev/null 2>&1; then
        echo "==> Xcode Command Line Tools 설치를 시작합니다..."
        xcode-select --install
        echo "Xcode Command Line Tools 설치 완료 후 스크립트를 다시 실행해 주세요."
        exit 1
    fi
elif [ "$OS" = "Linux" ]; then
    echo "==> Linux 환경 감지: HID 및 시스템 트레이 필수 패키지 설치"
    if command -v apt-get >/dev/null 2>&1; then
        sudo apt-get update
        sudo apt-get install -y \
            build-essential pkg-config \
            libudev-dev libusb-1.0-0-dev \
            libgtk-3-dev libayatana-appindicator3-dev libxdo-dev
    elif command -v dnf >/dev/null 2>&1; then
        sudo dnf install -y \
            gcc pkgconf-pkg-config \
            systemd-devel libusb1-devel \
            gtk3-devel libappindicator-gtk3-devel xdotool
    elif command -v pacman >/dev/null 2>&1; then
        sudo pacman -S --needed --noconfirm \
            base-devel pkgconf systemd-libs libusb \
            gtk3 libappindicator-gtk3 xdotool
    else
        echo "지원하지 않는 Linux 패키지 매니저입니다. libudev, libusb, gtk3, appindicator 개발 패키지를 수동 설치해 주세요."
    fi
fi

# 2. Rust(rustup) 설치 확인
if ! command -v cargo >/dev/null 2>&1; then
    echo "==> Rust(rustup)가 설치되어 있지 않습니다. 자동 설치를 진행합니다..."
    curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y
    # shellcheck disable=SC1091
    source "$HOME/.cargo/env"
fi

echo "==> Rust 버전: $(rustc --version)"

# 3. Cargo 크레이트 의존성 일괄 다운로드
SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
PROJECT_ROOT="$(cd "$SCRIPT_DIR/.." && pwd)"
cd "$PROJECT_ROOT"

echo "==> Cargo 의존성 다운로드 중..."
cargo fetch

echo "==> 모든 의존성 설치가 완료되었습니다!"
echo "    실행: cargo run"
echo "    릴리즈 빌드: cargo build --release"
