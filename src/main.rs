use hidapi::HidApi;

// 로지텍의 고유 제조사 ID (Vendor ID)
const LOGITECH_VID: u16 = 0x046D;

fn main() {
    // 1. OS의 USB HID 시스템에 접근할 수 있는 핸들 생성
    let api = HidApi::new().expect("HidApi 초기화에 실패했습니다");

    println!("=== 연결된 로지텍 장치 목록 ===");

    // 2. 연결된 모든 HID 장치를 하나씩 순회
    for device in api.device_list() {
        // 로지텍 장치이면서, HID++ 통신 전용 통로(0xFF00)인 것만 출력
        if device.vendor_id() == LOGITECH_VID && device.usage_page() == 0xFF00 {
            println!(
                "PID: 0x{:04X} | Usage: 0x{:04X} | 이름: {:?}",
                device.product_id(),
                device.usage(),
                device.product_string()
            );
        }
    }
}
