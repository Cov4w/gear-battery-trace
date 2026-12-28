# gear-battery-trace

무선 게이밍 기기의 배터리 잔량을 초경량 백그라운드에서 추적하고, 잔량이 일정 수준 이하로 떨어지면 OS 알림을 보내주는 Rust 기반 데스크톱 트레이 앱입니다.

---

## 주요 기능

- **멀티 브랜드 무선 기기 자동 탐지 (Logitech · Razer · Pulsar · Bluetooth/시스템 기기)**:
  - **Logitech**: VID(`0x046D`)의 모든 HID++ 2.0 기기(USB 유선·블루투스 직결 및 LIGHTSPEED / Unifying / Bolt 수신기 슬롯) 자동 스캔
  - **Razer**: VID(`0x1532`)의 90바이트 HID Feature Report 무선 마우스(HyperSpeed 동글·유선 연결) 자동 스캔 및 Transaction ID(`0x1F` → `0x3F` → `0xFF`) 자동 탐색
  - **Pulsar**: VID(`0x3710`)의 17바이트 HID 벤더 프로토콜(`UsagePage 0xFF02`, `Report ID 0x08`, `cmd 0x04`) 무선 마우스·8K 동글 자동 스캔 및 배터리/충전 상태 조회
  - **추가 기기 탐색 (Bluetooth / 시스템 기기)**: 트레이 우클릭 → `추가 기기 탐색...`에서 연결된 Bluetooth 헤드셋·이어폰(AirPods, Marshall 등)을 스캔해 추적 가능 여부를 확인하고 클릭으로 추적 대상에 추가/제거 (macOS IOKit `Part Identifier` 지원으로 AirPods `(L)`/`(R)`/`(Case)` 구분 표시)
- **공식 소프트웨어 공존 안정화 (G HUB & Synapse)**: 입력 버퍼 플러시, `SW_ID` 순환(`0x0B`~`0x0F`), 비정상 응답 필터링, 최대 3회 재시도 및 연속 실패 3회 미만 시 직전 정상 값 유지로 G HUB / Synapse 동시 실행 시에도 안정적으로 동작합니다.
- **컴팩트 가로형 위젯 & 270° 도넛 카드 전환 + 자석 스냅**: 트레이 `설정 → 컴팩트 위젯 모드`에서 면적 약 1/3 크기의 가로형 위젯과 기존 270° 도넛 카드 중 선택할 수 있으며, 드래그 시 화면 가장자리에 자석처럼 스냅되고 마지막 창 위치를 기억합니다. 상단 호버 시 OS 스타일(macOS 신호등 / Windows 캡션 버튼) 최소화·종료 컨트롤(`닫기(×) 시 트레이로 최소화` 옵션 지원)을 제공하며, `색상 변경...`에서 RGB/HSL 커스텀 색상을, `기기 관리...`에서 별명(Alias)·숨김·마우스 DPI(Logitech HID++ `0x2201` / Razer `04:85·04:05`)를 설정할 수 있습니다.
- **저메모리 모드 (팝업 프로세스 분리)**: 평소 백그라운드에서는 GUI/GPU 컨텍스트 없이 `winit` 최소 이벤트 루프·트레이·폴러만 상주하고, 아이콘 클릭 시에만 `--popup` 서브프로세스를 띄워 닫을 때 GPU 메모리를 즉시 반환합니다.
- **저전력 & 완충(100%) OS 알림 (히스테리시스 & 설정 저장)**: 트레이 우클릭 메뉴에서 저전력 알림 기준(`끄기` / `10%`~`50%`, 기본 `20%`), `완충(100%) 알림`(충전 중 100% 도달 시 1회 안내), 저메모리 모드를 변경·영구 저장할 수 있으며, 기기별 중복 알림을 방지합니다.
- **크로스플랫폼 트레이 & 안정성**: 팝업을 열지 않아도 트레이 우클릭 메뉴 상단에서 기기별 현재 잔량을 즉시 확인할 수 있습니다. macOS(메뉴바 템플릿 아이콘 & 최저 잔량 요약, `LaunchAgent` 로그인 시 자동 실행, `.app` 번들) 및 Windows 10/11(작업표시줄 트레이 툴팁 잔량, `HKCU\...\Run` 시작 시 자동 실행, 정적 CRT 단독 `.exe`)을 지원하며 OS 네이티브 단일 인스턴스 락(`flock` / `CreateMutexW`)으로 중복 실행을 방지합니다.

---

## 현재 지원 기기

| 브랜드 | 연결 방식 / 수신기 | VID | 프로토콜 (자동 감지) |
| --- | --- | --- | --- |
| Logitech | LIGHTSPEED / Unifying / Bolt 수신기 (`0x01`~`0x06`), 유선·Bluetooth 직결 (`0xFF`) | `0x046D` | HID++ 2.0 (`0x1004` Unified Battery, `0x1000` Battery Status, `0x1001` Battery Voltage) |
| Razer | HyperSpeed 2.4GHz 동글 / USB 유선 연결 (무선 마우스) | `0x1532` | 90바이트 HID Feature Report (`Class 0x07`, `0x80` 배터리 / `0x84` 충전 상태, TxID `0x1F`/`0x3F`/`0xFF`) |
| Pulsar | 8K 동글 (Gen.2) / 2.4GHz 무선 마우스 | `0x3710` | 17바이트 HID 벤더 프로토콜 (`UsagePage 0xFF02`, `Report ID 0x08`, `cmd 0x04`, 체크섬 `0x55 - sum`) |
| Bluetooth / 시스템 기기 | AirPods, Bluetooth 헤드셋·주변기기 (`추가 기기 탐색...`으로 선택 등록) | 브랜드 무관 | macOS: IOKit `IOPSCopyPowerSourcesByType(4)` (`(L)`/`(R)`/`(Case)` 지원) / Windows: Bluetooth PnP 배터리 속성 |

> macOS에서 Razer 등 USB HID 장치를 조회하려면 `시스템 설정 → 개인정보 보호 및 보안 → 입력 모니터링`에 터미널(또는 실행 앱) 권한을 허용해야 합니다. 추후 Pulsar 등 추가 브랜드도 확장할 예정입니다.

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
# 크기·속도 최적화된 릴리즈 빌드
# (Windows에서는 콘솔 창 자동 숨김 + .cargo/config.toml의 +crt-static으로 단독 실행 .exe 생성)
cargo build --release

# macOS 응용 프로그램 번들(.app) 및 배포용 .zip 생성
./scripts/package-macos.sh
```

> **자동 빌드 다운로드 (Windows `.exe` / macOS `.app.zip`)**: `master` 푸시 또는 `v*` 태그 푸시 시 GitHub Actions(`.github/workflows/release.yml`)가 Windows 단독 `.exe`와 macOS `.app.zip`을 자동 빌드합니다. GitHub 저장소의 **Actions → 최신 실행 → Artifacts** 또는 **Releases**에서 바로 다운로드할 수 있습니다.

```bash
# 단위 테스트 실행 (Logitech HID++/DPI, Razer 90B/DPI, Pulsar 17B, Bluetooth/AirPods, 자석 스냅, 컴팩트 UI, Windows StartupApproved 자동 실행 등 44건)
cargo test

# 실제 연결된 Razer 무선 마우스 배터리 조회 수동 테스트
cargo test probe_real_razer -- --ignored --nocapture

# 실제 연결된 Pulsar 무선 마우스 배터리 조회 수동 테스트
cargo test probe_real_pulsar -- --ignored --nocapture

# 실제 연결된 Bluetooth/AirPods·HID 기기 탐색 수동 테스트
cargo test probe_real_discovery -- --ignored --nocapture

# 실제 OS 알림 수동 테스트
cargo test send_real_os_notification -- --ignored --nocapture
```

### 배포 파일 실행 안내 (macOS / Windows)

- **macOS (`Gear-Battery-Trace-macos-arm64.zip`)**:
  1. 압축을 풀어 `Gear Battery Trace.app`을 `/Applications`로 이동
  2. 최초 1회 터미널에서 Gatekeeper 격리 해제:
     ```bash
     xattr -cr "/Applications/Gear Battery Trace.app"
     ```
  3. 실행 후 USB/Razer 마우스 조회 시 `시스템 설정 → 개인정보 보호 및 보안 → 입력 모니터링`에서 앱 권한 허용 후 재실행
- **Windows (`gear-battery-trace.exe`)**:
  - 정적 CRT(`+crt-static`)가 적용된 단독 실행 파일입니다.
  - 최초 실행 시 Windows SmartScreen 경고가 뜨면 **`추가 정보` → `실행`**을 선택하세요.

---

## 사용 방법

| 동작 | 결과 |
| --- | --- |
| 트레이 / 메뉴바 아이콘 **좌클릭** | 배터리 팝업 카드 열기 / 숨기기 토글 |
| 트레이 / 메뉴바 아이콘 **우클릭** | 컨텍스트 메뉴 (상단 기기별 실시간 잔량 표시, `열기 / 숨기기`, `추가 기기 탐색...`, `색상 변경...`, `기기 관리...`, `설정 → 저메모리 모드 / 로그인 시 자동 실행 / 완충(100%) 알림 / 닫기(×) 시 트레이로 최소화 / 컴팩트 위젯 모드 / 저전력 알림 기준`, `종료`) |
| 팝업 카드 **드래그** | 창 위치 이동 |
| 팝업 카드 상단 **호버 → 최소화(`−`)** 또는 `ESC` | 팝업 창만 숨기기 / 닫기 (백그라운드 폴링 유지) |
| 팝업 카드 상단 **호버 → 종료(`×`)** | 확인 오버레이(`Cancel` / `Quit`, `ESC` 취소 · `Enter` 확인) 후 앱 완전 종료 |
| 트레이 메뉴 → **종료** | 앱 완전 종료 |

### 설정 파일 경로

- **macOS / Linux**: `~/.config/gear-battery-trace/config.txt`
- **Windows**: `%APPDATA%\gear-battery-trace\config.txt`

---

## 프로젝트 구조

```text
gear-battery-trace/
├── .cargo/
│   └── config.toml       # Windows MSVC 빌드 시 CRT 정적 링크(+crt-static) 설정
├── .github/workflows/
│   └── release.yml       # GitHub Actions Windows(.exe) & macOS(.app.zip) 자동 빌드/릴리즈
├── Cargo.toml            # 의존성 및 릴리즈 최적화 설정 (eframe, hidapi, notify-rust, tray-icon, winit)
├── CHANGELOG.md          # 기능 추가·성능 최적화·버그 수정 이력
├── rust-toolchain.toml   # Rust stable 툴체인 고정
├── scripts/
│   ├── setup.sh          # macOS / Linux 원클릭 의존성 설치 스크립트
│   ├── setup.ps1         # Windows 10/11 원클릭 의존성 설치 스크립트
│   └── package-macos.sh  # macOS .app 번들 및 배포용 .zip 패키징 스크립트
└── src/
    ├── main.rs           # CLI 인자(`--popup`, `--discover`, `--colors`, `--manage`, `--relaunch`) 분기 및 실행 모드 진입점
    ├── instance_lock.rs  # 단일 인스턴스 락 (macOS/Linux flock, Windows CreateMutexW)으로 중복 실행 방지
    ├── autostart.rs      # OS 로그인 시 자동 실행 (macOS LaunchAgent plist / Windows HKCU\...\Run 레지스트리)
    ├── color_picker.rs   # 다크 테마 RGB/HSL 색상 선택기 (24색 팔레트, 2D 스펙트럼 Mesh, 명도 바)
    ├── config.rs         # 사용자 설정·기기별 색상 영구 저장 및 저메모리 모드 배터리 스냅샷 직렬화
    ├── device.rs         # 브랜드 독립 도메인 모델(DeviceBattery), BatteryProvider, BatteryCache, 공용 HID/재시도 헬퍼
    ├── logitech.rs       # Logitech HID++ 2.0 기기 스캔, 프로토콜 자동 감지 및 배터리 조회
    ├── razer.rs          # Razer 90바이트 HID Feature Report 기기 스캔 및 배터리/충전 조회
    ├── pulsar.rs         # Pulsar 17바이트 HID(0xFF02 / Report ID 0x08) 기기 스캔 및 배터리/충전 조회
    ├── system_bt.rs      # 추가 기기 탐색 및 사용자 등록 Bluetooth/시스템 기기 프로바이더 (macOS IOKit / Windows PnP)
    ├── poller.rs         # 공통 백그라운드 멀티 브랜드(Logitech/Razer/Pulsar/Bluetooth) 폴링 스레드 및 알림 연동
    ├── resident.rs       # 상주 모드 (단일 프로세스 eframe + 트레이)
    ├── low_memory.rs     # 저메모리 트레이 데몬(winit) 및 --popup 서브프로세스
    ├── ui.rs             # 다중 기기 카드 UI, 추가 기기 탐색 리스트, OS별 상단 호버 컨트롤, 확인 오버레이
    ├── gauge.rs          # egui Painter 기반 270도 오픈형 도넛 게이지 위젯
    ├── notifier.rs       # 기기별 저전력 OS 알림 및 히스테리시스 상태 관리
    └── tray.rs           # 크로스플랫폼 시스템 트레이 아이콘/메뉴 및 잔량 표시
```

---

## 로드맵

- [x] Logitech 범용 HID++ 2.0 자동 탐지 및 다중 기기 배터리 조회 (G HUB 공존 지원)
- [x] 타이틀바 없는 둥근 다중 카드형 도넛 게이지 UI 및 OS별 상단 호버 컨트롤
- [x] 백그라운드 주기 폴링, 자동 재연결 및 저메모리 모드(트레이 데몬 + `--popup` 분리)
- [x] 기기별 저전력 OS 알림, 히스테리시스 중복 방지 및 트레이 설정 메뉴(영구 저장)
- [x] macOS 메뉴바 / Windows 10·11 시스템 트레이 연동
- [x] Razer 무선 마우스(90바이트 HID Feature Report) 자동 탐지 및 Synapse 공존 대응
- [x] 추가 기기 탐색 UI 및 Bluetooth 헤드셋·AirPods(`(L)`/`(R)`/`(Case)`) 추적 지원
- [x] macOS(`LaunchAgent`) · Windows(`HKCU\...\Run`) 로그인 시 자동 실행 및 중복 실행 방지(단일 인스턴스 락) 구현
- [x] 기기별 도넛 게이지 커스텀 색상 변경 UI (`색상 변경...`, RGB/HSL 선택기 & 영구 저장)
- [x] 실사용 UX 확장 (완충 100% OS 알림, 기기 별명·숨김 `기기 관리...`, 트레이 우클릭 잔량 즉시 표시, 예상 남은 사용 시간 `~12h left`)
- [x] Pulsar 무선 마우스·8K 동글(17바이트 HID `0xFF02` / `Report ID 0x08`) 자동 탐지 및 실기기 검증
- [ ] 추가 게이밍 브랜드(SteelSeries / Corsair 등) 지원 확장
- [ ] Steam Utilities 출시 준비 (Windows 우선 · 무료 체험 Demo · 다국어 UI 검토)
