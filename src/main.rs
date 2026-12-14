use hidapi::HidApi;

const LOGITECH_VID: u16 = 0x046D;
const TARGET_PID: u16 = 0xC53F;
const HIDPP_USAGE_PAGE: u16 = 0xFF00;
const HIDPP_LONG_USAGE: u16 = 0x0002; // 20바이트 Long 리포트 통로

fn main() {
    let api = HidApi::new().expect("HidApi 초기화 실패");

    // 1. 조건에 맞는 첫 번째 장치 정보 찾기 (find)
    let device_info = api
        .device_list()
        .find(|d| {
            d.vendor_id() == LOGITECH_VID
                && d.product_id() == TARGET_PID
                && d.usage_page() == HIDPP_USAGE_PAGE
                && d.usage() == HIDPP_LONG_USAGE
        })
        .expect("0xC53F (Usage 0x0002) 장치를 찾을 수 없습니다");

    // 2. 찾은 장치 실제로 열기 (통신 채널 연결)
    let device = device_info
        .open_device(&api)
        .expect("장치 열기 실패 (macOS 입력 모니터링 권한 확인 필요)");

    // 3. 보낼 20바이트 패킷 준비 (전부 0으로 초기화)
    let mut request = [0u8; 20];
    request[0] = 0x11; // Report ID: Long 리포트 (20바이트)
    request[1] = 0x01; // Device Index: 수신기에 연결된 1번 기기
    request[2] = 0x00; // Feature Index: 0x00 (IRoot - 기본 시스템 기능)
    request[3] = 0x11; // Function 1 (Ping) << 4 | SW_ID (0x1)
    request[4] = 0x00;
    request[5] = 0x00;
    request[6] = 0xAA; // 테스트용 임의 데이터 (기기가 이 값을 그대로 돌려줌)

    // 4. 패킷 전송
    device.write(&request).expect("패킷 전송 실패");
    println!("전송 완료: {:02X?}", request);

    // 5. 응답 받기 (최대 1000ms 대기)
    let mut response = [0u8; 20];
    let len = device
        .read_timeout(&mut response, 1000)
        .expect("응답 읽기 실패");

    println!("수신 ({len}바이트): {:02X?}", &response[..len]);
}
