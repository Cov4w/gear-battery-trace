# Changelog

이 문서는 `gear-battery-trace`의 주요 기능 추가, 성능 개선, 버그 수정 내역을 날짜별로 기록합니다.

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
