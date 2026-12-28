# Changelog

이 문서는 `gear-battery-trace`의 주요 기능 추가, 성능 개선, 버그 수정 내역을 날짜별로 기록합니다.

---

## 2026-12-24

### 성능 / 메모리 최적화 (Codex 2회 교차 검증 기반)
- **트레이 메뉴·툴팁 변경분 갱신 및 `MenuItem` 제자리 재사용** (`src/tray.rs`):
  - `last_tooltip`, `last_title`, `last_menu_lines` 캐시를 추가해 ETA 등 비표시 필드 변경 시 불필요한 AppKit/OS 트레이 갱신 차단 (성공 시에만 캐시 반영)
  - 우클릭 상단 기기 잔량 항목을 매번 삭제·재생성하지 않고 변경된 행만 `set_text()`로 제자리 갱신하고, 개수 변동 시 뒤에서부터 `remove()`·구분선 앞 오름차순 `insert()` 처리
- **무기기 HID 재스캔 백오프 및 불필요한 할당 제거** (`src/poller.rs`):
  - `HidApi::new()` 초기 열거 직후 첫 틱의 중복 `refresh_devices()` 제거 및 `refresh_devices()` 성공 시에만 `scan()` 수행
  - HID 기기 수 기준 스케줄러(`RescanSchedule`) 도입: 연결 중 **12초** 유지, HID 기기 0대일 때 **3→6→12→15초** 단계적 백오프(마지막 HID 소실 시 3초부터 재시도)로 유휴 시 HID 재스캔 빈도 80% 절감 및 힙 단편화 완화
  - 매 3초 `device_aliases` `HashMap` 전체 복제 제거
- **방전 추정기 오래된 기기 ID 정리** (`src/device.rs`):
  - `DischargeEstimator`에 `last_seen` 기반 1시간 만료 검사(복귀 ID 사전 만료 포함) 및 `prune_stale()` 추가

### 테스트
- `cargo clippy --all-targets`: 경고 0개
- `cargo test`: 37 passed / 0 failed (`rescan_schedule_backs_off_when_empty_and_resets_on_disconnect` 추가, `DischargeEstimator` 만료·정리 검증 확장)

---

## 2026-12-28

### 기능 확장 & 버그 수정 (유저 피드백 7종 반영)
- **Windows 자동 실행 레지스트리 버그 수정** (`src/autostart.rs`):
  - `HKCU\...\Run` 값 존재 여부만 보던 기존 방식에서 등록 실행 파일 경로 일치 여부와 Windows 10/11 `Explorer\StartupApproved\Run` 비활성 플래그(`0x03`/`0x07`)까지 함께 검증하도록 보강
  - 활성화 시 현재 실행 경로로 갱신 및 `StartupApproved\Run` 비활성 기록 정리
- **닫기(`×`) 시 트레이로 최소화 옵션 & 저메모리 설정 동기화** (`src/config.rs`, `src/tray.rs`, `src/ui.rs`, `src/resident.rs`, `src/low_memory.rs`):
  - `설정 → 닫기(×) 시 트레이로 최소화` 토글 추가 (`close_to_tray=true/false`)
  - `PopupApp`에서 1초 주기로 설정 변경을 재로드하고 `reload_and_save()`로 저장 시 데몬 설정 덮어쓰기 방지
- **안티앨리어싱 배터리 트레이 아이콘 리디자인** (`src/tray.rs`):
  - 4×4 슈퍼샘플링 기반 둥근 배터리 실루엣(본체·단자·3칸 게이지) 코드 렌더링으로 교체 (macOS 템플릿 알파 / Windows 컬러 유지)
- **가로형 컴팩트 위젯 모드 전환 & 화면 가장자리 자석 스냅** (`src/gauge.rs`, `src/ui.rs`, `src/config.rs`, `src/resident.rs`, `src/low_memory.rs`):
  - 기존 정사각형 도넛 카드 대비 약 1/3 면적의 가로형 컴팩트 행(`draw_compact_row`) 및 `설정 → 컴팩트 위젯 모드` 전환 토글 추가 (`confirm_quit` 최소 창 크기 보장)
  - `Frame::winit_window()` 물리 좌표 기반 멀티 모니터·혼합 DPI 화면 가장자리 자석 스냅(`snap_to_monitor_edges`) 및 모니터 범위 검증 위치 복원(`window_pos`) 구현
- **마우스 DPI 조회 & 수정** (`src/device.rs`, `src/logitech.rs`, `src/razer.rs`, `src/poller.rs`, `src/ui.rs`, `src/resident.rs`, `src/low_memory.rs`):
  - Logitech HID++ 2.0 `0x2201`(Adjustable DPI) 및 Razer 90B `Class 0x04 / Cmd 0x85·0x05`(VarStore) 조회·쓰기 지원 (`100..=25600` 클램핑)
  - `기기 관리...` 화면에 `DPI` 프리셋(`400`~`3200`) 및 직접 입력 UI 추가, 저메모리 모드 `SET_DPI` stdout IPC 연동

### 리팩터링 & 테스트
- `gauge.rs` 공용 색상·상태 헬퍼(`resolve_gauge_color`, `status_label`) 및 `ui.rs` `primary_button()` 추출
- `cargo clippy --all-targets`: 경고 0개
- `cargo test`: 44 passed / 0 failed (Windows `StartupApproved` 파싱, 자석 스냅, 컴팩트 크기, Logitech/Razer DPI 패킷 테스트 추가)

---

## 2026-12-25

### 기능 확장 (Pulsar 무선 마우스 지원)
- **Pulsar 17바이트 HID 벤더 프로토콜 지원** (`src/pulsar.rs`, `src/poller.rs`, `src/system_bt.rs`, `src/main.rs`):
  - VID `0x3710`의 제어 컬렉션(`UsagePage 0xFF02` / `Usage 0x02`, Linux `Interface 1` 폴백)을 자동 스캔하는 `PulsarManager` 구현
  - `Report ID 0x08` / `cmd 0x04` 17바이트 배터리 조회 패킷, `0x55 - sum(0..16)` 체크섬 검증, `Byte 2 == 0x00` 상태 검증 및 `BatteryCache` 유예 캐시·재시도 적용
  - `LED 8K Dongle Gen.2` (`0x3710:0x5502`) 실기기에서 배터리 잔량(`75%`, `4017 mV`)·충전 상태·절전 오프라인 처리 정상 검증

### 리팩터링
- **HID 프로바이더 공용 상수·생성자·캐시 헬퍼 통합** (`src/device.rs`, `src/pulsar.rs`, `src/razer.rs`, `src/logitech.rs`, `src/system_bt.rs`):
  - 중복 선언되던 브랜드 VID 상수(`LOGITECH_VID`, `RAZER_VID`, `PULSAR_VID`)를 `device.rs`로 단일화
  - `DeviceBattery::new()` 및 `BatteryCache::apply_result()` 헬퍼로 프로바이더별 생성·오류 유예 보일러플레이트 통합
  - `PulsarManager::scan()`에 물리적 분리 인터페이스 정리(`retain`) 추가 및 `is_pulsar_candidate_interface()` 순수 함수 분리

### 테스트
- `cargo clippy --all-targets`: 경고 0개
- `cargo test`: 40 passed / 0 failed (`builds_valid_17byte_battery_request`, `matches_pulsar_candidate_interfaces`, `parses_valid_response_and_rejects_invalid_or_offline`, 수동 실기기 테스트 `probe_real_pulsar_devices` 추가)

---

## 2026-12-23

### 기능 확장 (실사용 UX 4종)
- **완충(100%) OS 알림 옵션** (`src/notifier.rs`, `src/config.rs`, `src/poller.rs`, `src/tray.rs`):
  - 충전 중 100% 도달 시 OS 알림을 1회 발송하고 케이블 분리 또는 95% 이하로 내려가기 전까지 중복 발송을 방지하는 히스테리시스 구현
  - 트레이 `설정 → 완충(100%) 알림` 체크 토글 및 `config.txt`(`notify_full_charge=true/false`) 영구 저장 지원
- **기기 별명(Alias) 변경 & 카드/트레이 숨김** (`src/ui.rs`, `src/config.rs`, `src/tray.rs`, `src/resident.rs`, `src/low_memory.rs`, `src/main.rs`):
  - 트레이 우클릭 메뉴에 `기기 관리...` 추가 (저메모리 모드 `--popup --manage` 및 `RELOAD_CONFIG` 즉시 동기화 지원)
  - 긴 모델명을 짧은 별명으로 변경(`device_alias=<원본>\t<별명>`)하거나 특정 기기를 카드·트레이 표시에서 숨김/표시(`hidden_device=<원본>`) 가능
- **트레이 우클릭 메뉴 상단 기기 잔량 즉시 표시** (`src/tray.rs`):
  - 팝업을 열지 않아도 트레이 우클릭 메뉴 상단 읽기 전용 항목으로 연결된 기기별 현재 잔량(`%` · `⚡`)과 별명을 바로 확인
- **예상 남은 사용 시간(`~12h left`)** (`src/device.rs`, `src/poller.rs`, `src/gauge.rs`, `src/config.rs`):
  - `DischargeEstimator`로 기기별 방전 속도(최소 2% 감소 & 2분 이상 누적 시)를 추적해 도넛 게이지 하단에 예상 남은 시간(`~45m left`, `~2h 30m left`, `~12h left`) 표시 및 `state.txt` 직렬화 연동

### 리팩터링
- **카드 렌더링 컨텍스트·트레이 보류 상태·공용 헬퍼 정리** (`src/ui.rs`, `src/color_picker.rs`, `src/resident.rs`, `src/low_memory.rs`, `src/config.rs`, `src/notifier.rs`):
  - `CardRenderContext` 도입 및 `CardViewState::render` 메서드 통합으로 `render_battery_card` 10-인자(`#[allow(clippy::too_many_arguments)]`) 제거
  - `ui.rs`·`color_picker.rs`의 중복 기기 목록 수집을 `collect_device_names()` 공용 헬퍼로 통합
  - `resident.rs`의 6개 `pending_*` `Arc` 필드를 단일 `PendingTrayUpdates` 구조체로 통합
  - `config.rs` 리스트 직렬화(`write_clean_list`) 및 `notifier.rs` 알림 발송(`send_notification`) 중복 제거

### 테스트
- `cargo clippy --all-targets`: 경고 0개
- `cargo test`: 36 passed / 0 failed (`discharge_estimator_computes_remaining_minutes_and_resets_on_charge`, `full_charge_notification_fires_once_and_resets_when_unplugged`, `formats_estimated_remaining_time`, 별명·숨김·`--manage` 테스트 추가)

---

## 2026-12-21

### 기능 확장 (중복 실행 방지 & macOS 로그인 시 자동 실행)
- **단일 인스턴스 락 (중복 실행 방지)** (`src/instance_lock.rs`, `src/main.rs`):
  - 외부 의존성 추가 없이 OS 네이티브 FFI(`macOS`/`Linux`: `<temp_dir>/gear-battery-trace.lock`에 대한 `flock(LOCK_EX | LOCK_NB)`, `Windows`: `CreateMutexW("Local\\gear-battery-trace-single-instance")`)로 중복 실행 시 트레이 아이콘 중첩 및 HID 패킷 충돌 방지
  - `--popup` 서브프로세스는 락을 우회하고, 모드 전환 재실행(`--relaunch`) 시 기존 인스턴스가 락을 해제할 때까지 최대 2초(50ms 간격) 대기 후 자연스럽게 인계
- **macOS 로그인 시 자동 실행 (`LaunchAgent`)** (`src/autostart.rs`, `src/tray.rs`):
  - `~/Library/LaunchAgents/com.cov4.gear-battery-trace.plist` 생성/삭제(`RunAtLoad = true`, `KeepAlive = false`, XML 경로 이스케이프) 구현
  - 트레이 `설정` 서브메뉴의 자동 실행 토글을 `autostart::menu_label()`로 통합해 macOS(`로그인 시 자동 실행`)와 Windows(`Windows 시작 시 자동 실행`) 모두 지원

### 리팩터링
- **단일 인스턴스 락·자동 실행·CLI 분기 구조화** (`src/instance_lock.rs`, `src/autostart.rs`, `src/main.rs`, `src/low_memory.rs`):
  - `instance_lock.rs`의 Windows `kernel32` FFI 중복 선언을 `win_ffi` 모듈로 통합하고 `--relaunch` 재시도 루프를 순수 헬퍼(`acquire_with_retry`)로 분리
  - `autostart.rs`의 `set_enabled()` OS별 분기를 `apply_enabled()`로 정리하고 macOS plist 쓰기/삭제 헬퍼(`write_macos_plist`, `remove_macos_plist`) 추출
  - `main.rs`의 CLI 인자 처리를 `LaunchCommand` + `parse_launch_command()`로 구조화하고 `low_memory.rs`의 `&PathBuf` 인자를 `&Path`로 정리

### 테스트
- `cargo clippy --all-targets`: 경고 0개
- `cargo test`: 33 passed / 0 failed (`flock_blocks_second_instance_and_releases_on_drop`, `acquire_with_retry_waits_only_when_relaunch_enabled`, `builds_valid_macos_launch_agent_plist_with_xml_escaping`, `writes_and_idempotently_removes_macos_plist`, `parses_launch_commands` 추가)

---

## 2026-12-18

### 기능 확장 (기기별 도넛 게이지 커스텀 색상 변경)
- **다크 테마 RGB/HSL 색상 선택기 구현** (`src/color_picker.rs`, `src/tray.rs`, `src/ui.rs`, `src/gauge.rs`, `src/config.rs`, `src/resident.rs`, `src/low_memory.rs`, `src/main.rs`):
  - 트레이 우클릭 메뉴에 `색상 변경...` 항목 추가 (상주 모드 및 저메모리 모드 `--popup --colors` 지원)
  - **2단계 색상 변경 흐름**: 먼저 현재·이전 연결 이력이 있는 기기 목록(`known_device=...` 영구 저장)을 표시하고, 기기를 선택하면 24색 기본 팔레트 · GPU 정점 보간 `egui::Mesh` 2D Hue×Saturation 스펙트럼 · 세로 명도(Lightness) 바 · `R`/`G`/`B` 수치 입력 화면으로 전환 (`← Devices` / `ESC`로 단계별 뒤로가기)
  - `config.txt`에 `device_color=<기기명>\t#RRGGBB` 및 `known_device=<기기명>` 형식으로 영구 저장

### 버그 수정 (팝업 중첩 실행·프리징 및 창 중앙 배치)
- **저메모리 팝업 중첩 실행·데몬 프리징 수정** (`src/low_memory.rs`):
  - `DaemonEvent::PopupClosed { pid, quit_app }`에 PID를 포함해 이전 팝업의 지연 EOF 이벤트가 새 팝업을 회수·블로킹하던 레이스 컨디션 해결
  - 팝업 생명주기를 `PopupManager`로 분리하고 250ms 연타 디바운스 및 실행 전 기존 팝업 정리 보장
- **GUI 창 화면 중앙 표시** (`src/ui.rs`):
  - `card_native_options()`에 `centered: true` 적용해 macOS·Windows 모두에서 화면 정중앙에 표시

### 리팩터링
- **카드 UI 상태 캡슐화 및 공용 스타일·헬퍼 통합** (`src/ui.rs`, `src/color_picker.rs`, `src/resident.rs`, `src/low_memory.rs`, `src/config.rs`):
  - `ResidentApp`·`PopupApp`의 중복 UI 상태 필드와 전환·`ESC`·창 크기 동기화를 `CardViewState`로 캡슐화
  - `ui.rs`·`color_picker.rs`의 공용 테마 상수·`dark_button()`·`draw_list_row_rect()`·`handle_window_drag()`·`resolve_device_color()`·`show_and_focus_window()` 통합
  - `config.rs`의 중복 기기 리스트 삽입을 `push_unique()` 헬퍼로 정리

### 테스트
- `cargo clippy --all-targets`: 경고 0개
- `cargo test`: 28 passed / 0 failed (`hsl_rgb_round_trip_for_primary_and_custom_colors`, `device_color` 설정 직렬화, `colors` 메뉴 액션 파싱 추가)

---

## 2026-12-17

### 기능 확장 (추가 기기 탐색 & Bluetooth/AirPods 추적)
- **추가 기기 탐색 UI & 시스템 블루투스 프로바이더** (`src/system_bt.rs`, `src/ui.rs`, `src/tray.rs`, `src/config.rs`, `src/poller.rs`, `src/resident.rs`, `src/low_memory.rs`, `src/main.rs`):
  - 트레이 우클릭 메뉴에 `추가 기기 탐색...` 항목 추가 (`Auto` / `Tracking` / `Trackable` / `Unsupported` 상태 목록 표시)
  - 추적 가능한 기기 클릭 시 추가/제거 확인 오버레이(`Add to tracking?` / `Stop tracking?`)를 거쳐 `config.txt`(`tracked_device=...`)에 영구 저장 및 재시작 없이 즉시 반영 (`--popup --discover` + `RELOAD_CONFIG` 파이프 신호 지원)
  - **OS별 분기 조회**:
    - **macOS**: IOKit `IOPSCopyPowerSourcesByType(4)` 직접 FFI 호출(서브프로세스 0) + `"Part Identifier"` 기반으로 `AirPods (L)` / `AirPods (R)` / `AirPods (Case)` 정확 구분·정렬
    - **Windows**: Bluetooth PnP 배터리 속성(`DEVPKEY_Device_BatteryPlusCharging`) 조회 (창 숨김 플래그 `CREATE_NO_WINDOW` 적용)
  - 등록된 시스템 기기가 없을 때는 OS 조회를 완전히 건너뛰어 1.6 MB 저메모리·저CPU 유지

### 버그 수정 (macOS 메뉴바 아이콘 사라짐)
- **macOS 메뉴바 노치 가림 및 포그라운드 점유 수정** (`src/tray.rs`, `src/ui.rs`):
  - 다중 기기 연결 시 메뉴바 텍스트가 길어져 MacBook 노치 뒤로 아이콘이 숨겨지던 문제를 해결하기 위해 최저 잔량 1개(` 80%`)만 간결하게 표시하도록 축소
  - macOS `eframe` 창에도 `ActivationPolicy::Accessory`를 적용해 팝업을 열어도 상단 메뉴바를 점유·축소하지 않도록 수정

- **Windows 시작 시 자동 실행** (`src/autostart.rs`, `src/tray.rs`, `src/resident.rs`, `src/low_memory.rs`):
  - Windows 트레이 `설정 → Windows 시작 시 자동 실행` 체크 항목 추가 (`HKCU\Software\Microsoft\Windows\CurrentVersion\Run` 레지스트리 등록/해제, `CREATE_NO_WINDOW`로 콘솔 창 깜빡임 방지)

### 리팩터링
- **확인 다이얼로그·ESC·숨김 명령 공통화** (`src/ui.rs`, `src/device.rs`, `src/system_bt.rs`, `src/resident.rs`, `src/low_memory.rs`):
  - 중복되던 종료 확인·기기 추가/제거 확인 오버레이를 `ConfirmDialogSpec` + `draw_confirm_dialog()`로 통합
  - `resident.rs`·`low_memory.rs`의 공통 `ESC` 상태 처리를 `ui::handle_card_escape()`로 추출
  - Windows `CREATE_NO_WINDOW` 명령 생성을 `device::hidden_command()`로 통합

### 테스트
- `cargo clippy --all-targets`: 경고 0개
- `cargo test`: 27 passed / 0 failed (Windows 자동 실행 경로 따옴표 포맷, macOS `Part Identifier` `L→R→Case` 정렬, Windows PnP 파싱, `tracked_device` 설정 직렬화, 메뉴 액션·축약 타이틀 포매팅 검증)
- 실제 기기 수동 테스트 (`probe_real_discovery`): `AirPods (L) 95%`, `AirPods (R) 96%`, `MAJOR IV 80%` 정상 조회 확인

---

## 2026-12-16

### 기능 확장 (Razer 무선 마우스 지원)
- **Razer 90바이트 HID Feature Report 지원** (`src/razer.rs`):
  - VID `0x1532` 전체 스캔 및 Transaction ID(`0x1F` → `0x3F` → `0xFF`) 자동 탐색으로 다양한 Razer 무선 마우스(HyperSpeed 동글·유선 연결) 지원
  - `Class 0x07` / `0x80`(배터리 잔량 0~255 → 0~100% 변환), `0x84`(충전 상태) 및 XOR CRC 검증 구현
  - **Razer Synapse 동시 실행 대응**: 일시적 `Protocol`/`Offline` 오류 시 35ms 간격 최대 3회 재시도, 연속 실패 3회 미만까지 `BatteryCache`로 직전 정상 배터리 값 유지
- **멀티 브랜드 통합 폴링** (`src/poller.rs`, `src/main.rs`, `src/ui.rs`):
  - `LogitechManager`와 `RazerManager`를 하나의 폴링 루프에서 통합 스캔·조회 (복수 브랜드·복수 마우스 동시 표시)
  - 대기 문구를 브랜드 중립 문구(`Searching for wireless devices...`)로 변경
- **문서 업데이트** (`README.md`, `rust-study-guide.html`):
  - Razer 지원 기기·권한 안내·테스트 명령어 및 최신 아키텍처 반영

### 버그 수정 (Windows 트레이 툴팁 · UI · macOS HID 공유 모드)
- **Windows 트레이 툴팁 갱신 수정** (`src/tray.rs`):
  - `tray-icon 0.28.0` Windows `set_tooltip()`의 `NIF_GUID` 누락 버그를 회피하기 위해 `.with_guid()` 제거
  - `NOTIFYICONDATAW.szTip` 127 UTF-16 제한을 초과하지 않도록 `truncate_utf16()` 말줄임 처리 및 갱신 실패 로깅 추가
- **macOS Razer 연결 시 마우스 포인터 멈춤 수정** (`Cargo.toml`, `src/poller.rs`, `src/razer.rs`):
  - `hidapi`에 `macos-shared-device` feature 활성화 및 `api.set_open_exclusive(false)` 명시로 마우스 HID 인터페이스(`0x0001/0x0002`) 독점(Seize) 방지
- **장치 검색 중 창 드래그 불가 및 Windows 하얀 모서리 수정** (`src/ui.rs`, `src/resident.rs`, `src/low_memory.rs`):
  - 검색 중 문구를 `Label::selectable(false)`로 변경하고 `window_drag` 인터랙션을 본문 뒤에 배치해 검색 중에도 드래그 이동 가능
  - Windows 타깃에서 `.with_transparent(false)`, `card_clear_color() = CARD_BG`, `CARD_CORNER_RADIUS = 0.0` 적용해 OpenGL 투명 모서리 하얀 빈 영역 제거

### 빌드 / 배포 개선
- **Windows 단독 실행 `.exe` 정적 CRT 링크** (`.cargo/config.toml`): Windows MSVC 타깃에 `-C target-feature=+crt-static`을 기본 적용해 `VCRUNTIME140.dll` 없이도 배포 가능
- **macOS `.app` 번들 패키징 및 GitHub Actions 통합 빌드** (`scripts/package-macos.sh`, `.github/workflows/release.yml`, `.gitignore`):
  - `LSUIElement=true`(Dock 아이콘 숨김)와 입력 모니터링 권한 안내가 포함된 `Gear Battery Trace.app` 및 배포용 `.zip` 자동 생성 스크립트 추가
  - GitHub Actions에서 Windows(`.exe`)와 macOS(`.app.zip`) 릴리즈 아티팩트·태그 릴리즈 동시 빌드 지원

### 리팩터링 (도메인 분리 및 프로바이더 추상화)
- **브랜드 독립 도메인 모듈 신설** (`src/device.rs`):
  - `DeviceBattery`를 `logitech.rs`에서 분리해 전 모듈의 브랜드 결합 제거
  - `BatteryProvider` 트레이트 및 공용 `BatteryCache`·`product_name_or`·`open_hid_api`·`retry_transient` 헬퍼 통합
- **폴러·프로토콜·설정 호출부 정리** (`src/poller.rs`, `src/logitech.rs`, `src/razer.rs`, `src/config.rs`, `src/resident.rs`, `src/low_memory.rs`):
  - `Vec<Box<dyn BatteryProvider>>` 기반 순회 및 `api.refresh_devices()` 단일 호출 통합
  - `logitech.rs`의 7-인자 `send_hidpp` 호출부를 `send_probe` / `send_battery_query`로 단순화하고 `AppConfig` 변경·저장 메서드 캡슐화

### 테스트
- `cargo clippy --all-targets`: 경고 0개
- `cargo test`: 경고 0개, 단위 테스트 24건 통과 (`retry_transient`, `BatteryCache`, `Razer` 리포트/CRC, `Logitech` HID++, 설정/상태 직렬화, UI/트레이 포매팅 등)
- 실제 기기 수동 테스트 (`probe_real_razer_devices`): `Razer DeathAdder V3 HyperSpeed` 정상 조회 확인

---

## 2026-12-14

### 기능 확장 (로지텍 범용 HID++ 2.0 & 다중 기기 지원)
- **로지텍 전체 기기 자동 스캔** (`src/logitech.rs`):
  - 단일 PID(`0xC53F`) 하드코딩을 제거하고 Logitech VID(`0x046D`)의 HID++ 2.0 인터페이스(`0xFF00/0x0002`, `0xFF43/0x0202`)를 전체 탐색하는 `LogitechManager` 구현
  - USB 유선/블루투스 직결(`0xFF`)과 다중 페어링 수신기 슬롯(`0x01`~`0x06`, Unifying/Bolt/LIGHTSPEED)을 모두 탐색
  - 배터리 Feature를 `0x1004`(Unified Battery) → `0x1000`(Battery Status) → `0x1001`(Battery Voltage) 순으로 자동 감지 및 파싱
  - HID++ `0x0005`(DeviceName)로 실제 모델명 조회 (미지원 시 HID 제품명 폴백)
  - `SW_ID` 및 에러 패킷(`0x8F`, `0xFF`) 매칭으로 비동기 알림 패킷 혼선 방지
- **다중 기기 UI·트레이·알림 연동**:
  - `src/main.rs`: 연결된 기기 수에 따라 최대 3열 그리드로 도넛 게이지를 배치하고 창 크기를 자동 조절, 15초마다(또는 연결 기기 0대일 때 즉시) 재탐색
  - `src/gauge.rs`: 도넛 안쪽 긴 모델명 말줄임(`…`) 처리
  - `src/tray.rs`: 여러 기기의 배터리 잔량(충전 시 `⚡`)을 툴팁 여러 줄 및 메뉴바 요약 텍스트(`85% · 42%`)로 표시
  - `src/notifier.rs`: `HashMap`으로 기기 ID별 저전력 히스테리시스 상태를 독립 관리하고 충전 중 알림 생략

### 성능 및 메모리 최적화
- **무제한 채널 누적 차단** (`src/main.rs`): `mpsc::channel()`을 최신 스냅샷 덮어쓰기 구조(`Arc<Mutex<SharedBatteries>>` + `Weak`)로 교체하고, 배터리 상태가 실제로 변했을 때만 갱신 및 `request_repaint()` 호출
- **반복 힙 할당 제거**:
  - `src/logitech.rs`: `DeviceBattery`·`LogicalDevice`의 `id`, `name`을 `Arc<str>`로 변경해 폴링마다 발생하는 문자열 복제 제거
  - `src/notifier.rs`: `get_mut(device_id)` 우선 조회로 이미 등록된 기기의 반복 `String` 할당 제거
  - `src/gauge.rs`: `draw_rounded_arc`의 `points.clone()` 제거 및 `truncate_name`의 `Cow<'_, str>` 반환으로 프레임당 불필요한 힙 할당 축소
- **릴리즈 빌드 최적화** (`Cargo.toml`): `[profile.release]`에 `opt-level = "s"`, `lto = true`, `codegen-units = 1`, `strip = true` 적용

### 버그 수정 (Logitech G HUB 동시 실행 충돌)
- **G HUB 공존 안정화** (`src/logitech.rs`):
  - 매 HID++ 요청 전 입력 버퍼 플러시(`drain_input_buffer`)로 G HUB 잔류 패킷 제거
  - `SW_ID`를 G HUB 주 사용 대역(`0x01`~`0x0A`) 밖인 `0x0B`~`0x0F`로 순환하고, `0x8F` 에러 및 `getProtocolVersion` Ping 에코 바이트 엄격 매칭
  - 충돌로 들어오는 비정상 `0%` / `0 mV` / 에러 상태(`status >= 5`) 패킷을 무효 처리하고 최대 3회 재시도
  - 배터리 조회 시 같은 Feature/Function의 G HUB 응답·브로드캐스트 패킷도 정상 값이면 재활용
  - 일시적 충돌 시 직전 정상 배터리 값을 최대 3회 폴링 동안 유지해 `0%` 튐·끊김 방지

### 기능 확장 (트레이 설정 메뉴 & 저메모리 모드)
- **영구 설정 관리** (`src/config.rs`): OS별 설정 경로(`~/.config/gear-battery-trace/config.txt` / `%APPDATA%\gear-battery-trace\config.txt`)에 모드 및 저전력 알림 기준을 저장·복원하고, 저메모리 모드용 배터리 스냅샷 파일 직렬화 구현
- **트레이 우클릭 설정 메뉴** (`src/tray.rs`):
  - `설정 → 저메모리 모드 (팝업 분리)` 토글 추가 (전환 시 설정 저장 후 즉시 해당 모드로 재시작)
  - `설정 → 저전력 알림 기준` 서브메뉴 추가 (끄기 / 10% / 15% / **20% (기본)** / 25% / 30% / 40% / 50%, 변경 즉시 반영 및 저장)
- **저메모리 모드 (2단계)** (`src/main.rs`, `Cargo.toml`):
  - 평소 백그라운드에서는 `eframe`/GPU 컨텍스트 없이 `winit` 최소 이벤트 루프 + 트레이 + HID++ 폴러만 실행
  - 트레이 아이콘 좌클릭 시에만 `--popup` 서브프로세스로 도넛 게이지 창을 띄우고, 닫으면 프로세스를 종료해 GPU 메모리를 OS에 즉시 반환
- **동적 알림 기준 반영** (`src/notifier.rs`): 실행 중 알림 임계값 변경(`set_threshold`) 및 `0%`(알림 끄기) 지원
- **팝업 상단 호버 컨트롤 & 창 동작 개선** (`src/main.rs`, `src/config.rs`):
  - 실행 OS에 맞춰 상단 호버 컨트롤 스타일 자동 분기: macOS 좌상단 신호등 버튼(빨강 `×` · 노랑 `−`), Windows/기타 OS 우상단 캡션 버튼(`[ — ][ × ]`)
  - 종료(`×`) 버튼 클릭 시 카드 내 종료 확인 오버레이(`Quit app?` — `Cancel` / `Quit`, `ESC` 취소·`Enter` 확인)를 거쳐 데몬 포함 완전 종료
  - `ESC` 또는 최소화(`−`) 클릭 시 `eframe` 팝업만 종료(또는 숨김)해 1.6 MB 절전 모드로 전환
  - `--popup` 창의 `.with_taskbar(false)`를 제거해 다른 창으로 전환 시 일반 앱처럼 뒤로 밀리며 유지되도록 개선
  - `config.rs`의 미사용 `reset_threshold` 메서드 경고 제거 (`reset_threshold_for` 공용 함수로 통합)

### 테스트
- `cargo test`: 경고 0개, 단위 테스트 10건 통과 (설정·상태 파일 직렬화, 동적 알림 기준·비활성화, HID++ 프로토콜 파싱 및 충돌 방지 검증)
