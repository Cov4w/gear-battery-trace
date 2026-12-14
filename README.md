# gear-battery-trace

무선 게이밍 기기의 배터리 잔량을 초경량 백그라운드에서 추적하고, 잔량이 일정 수준 이하로 떨어지면 OS 알림을 보내주는 Rust 기반 데스크톱 트레이 앱입니다.

---

## 주요 기능

- **시스템 트레이 / 메뉴바 상주**: 평소에는 백그라운드에 조용히 상주하며, 아이콘 클릭 시에만 도넛 게이지 팝업 카드를 토글합니다.
- **270° 오픈형 도넛 게이지 UI**: `egui` Painter 기반의 타이틀바 없는 다크 카드 UI (드래그 이동, `ESC` 숨김).
- **백그라운드 주기 폴링 & 자동 재연결**: `std::thread` + `mpsc` 채널로 5초마다 배터리를 조회하며, 마우스 절전/동글 재연결 시 자동으로 복구합니다.
- **저전력 OS 알림 (히스테리시스)**: 20% 이하 도달 시 OS 알림을 1회 발송하고, 30% 이상으로 회복되기 전까지 중복 알림을 방지합니다.
- **크로스플랫폼 지원**: macOS(메뉴바 템플릿 아이콘 & 잔량 표시) 및 Windows 10/11(작업표시줄 트레이 & 고정 GUID) 지원.

---

## 현재 지원 기기

| 브랜드 | 모델 / 수신기 | VID / PID | 프로토콜 |
| --- | --- | --- | --- |
| Logitech | LIGHTSPEED Receiver | `0x046D` / `0xC53F` | HID++ 4.2 (`BatteryStatus 0x1000`) |

> 추후 Razer, Pulsar 등 멀티 브랜드 자동 탐지로 확장할 예정입니다.

---

## 빠른 시작 (원클릭 의존성 설치)

저장소를 클론한 뒤 OS에 맞는 스크립트 한 번으로 Rust 툴체인, 시스템 라이브러리, Cargo 크레이트를 모두 설치할 수 있습니다.

### macOS / Linux

```bash
git clone https://github.com/Cov4w/gear-battery-trace.git
cd gear-battery-trace
./scripts/setup.sh
cargo run
```

### Windows 10 / 11 (PowerShell)

```powershell
git clone https://github.com/Cov4w/gear-battery-trace.git
cd gear-battery-trace
powershell -ExecutionPolicy Bypass -File .\scripts\setup.ps1
cargo run
```

### 릴리즈 빌드 및 테스트

```bash
# 최적화된 릴리즈 빌드 (Windows에서는 콘솔 창 자동 숨김)
cargo build --release

# 단위 테스트 실행 (히스테리시스 로직 검증)
cargo test

# 실제 OS 알림 수동 테스트
cargo test -- --ignored --nocapture
```

---

## 사용 방법

| 동작 | 결과 |
| --- | --- |
| 트레이 / 메뉴바 아이콘 **좌클릭** | 배터리 팝업 카드 열기 / 숨기기 토글 |
| 트레이 / 메뉴바 아이콘 **우클릭** | 컨텍스트 메뉴 (`열기 / 숨기기`, `종료`) |
| 팝업 카드 **드래그** | 창 위치 이동 |
| `ESC` (또는 `Cmd+W` / `Alt+F4`) | 팝업 창만 숨기기 (백그라운드 폴링 유지) |
| 트레이 메뉴 → **종료** | 앱 완전 종료 |

---

## 프로젝트 구조

```text
gear-battery-trace/
├── Cargo.toml            # 의존성 및 패키지 설정 (eframe, hidapi, notify-rust, tray-icon)
├── rust-toolchain.toml   # Rust stable 툴체인 고정
├── scripts/
│   ├── setup.sh          # macOS / Linux 원클릭 의존성 설치 스크립트
│   └── setup.ps1         # Windows 10/11 원클릭 의존성 설치 스크립트
└── src/
    ├── main.rs           # 앱 진입점, eframe GUI 루프, 백그라운드 폴링 스레드
    ├── logitech.rs       # Logitech HID++ 4.2 패킷 송수신 및 배터리 조회
    ├── gauge.rs          # egui Painter 기반 270도 오픈형 도넛 게이지 위젯
    ├── notifier.rs       # 저전력 OS 알림 및 히스테리시스 상태 관리 + 단위 테스트
    └── tray.rs           # 크로스플랫폼 시스템 트레이 아이콘/메뉴 및 창 토글 제어
```

---

## 로드맵

- [x] Logitech LIGHTSPEED 수신기 HID++ 배터리 조회
- [x] 타이틀바 없는 둥근 카드형 도넛 게이지 UI
- [x] 백그라운드 폴링(`std::thread` + `mpsc`) 및 자동 재연결
- [x] 저전력 OS 알림 및 히스테리시스 중복 방지
- [x] macOS 메뉴바 / Windows 10·11 시스템 트레이 연동
- [ ] Razer / Pulsar 무선 기기 지원 및 멀티 기기 자동 탐지
