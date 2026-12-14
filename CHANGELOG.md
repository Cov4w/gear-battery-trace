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

### 테스트
- `cargo test`: 경고 0개, 단위 테스트 6건 통과 (HID++ 인터페이스 매칭, 3종 배터리 프로토콜 파싱, 다중 기기 독립 히스테리시스 검증)
