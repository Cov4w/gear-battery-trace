use hidapi::{HidApi, HidDevice, HidError};

const LOGITECH_VID: u16 = 0x046D;
const TARGET_PID: u16 = 0xC53F;
const HIDPP_USAGE_PAGE: u16 = 0xFF00;
const HIDPP_LONG_USAGE: u16 = 0x0002;
const DEVICE_INDEX: u8 = 0x01;

// 로지텍의 3가지 배터리 Feature ID 목록
const BATTERY_FEATURES: [(u16, &str); 3] = [
    (0x1004, "UnifiedBattery (최신 %)"),
    (0x1001, "BatteryVoltage (게이밍 마우스 전압 mV)"),
    (0x1000, "BatteryStatus (구형 %)"),
];

fn main() {
    let api = HidApi::new().expect("HidApi 초기화 실패");

    let device_info = api
        .device_list()
        .find(|d| {
            d.vendor_id() == LOGITECH_VID
                && d.product_id() == TARGET_PID
                && d.usage_page() == HIDPP_USAGE_PAGE
                && d.usage() == HIDPP_LONG_USAGE
        })
        .expect("로지텍 수신기를 찾을 수 없습니다");

    let device = device_info.open_device(&api).expect("장치 열기 실패");

    for (feature_id, name) in BATTERY_FEATURES {
        let index = get_feature_index(&device, feature_id).expect("Feature 인덱스 조회 실패");

        if let Some(idx) = index {
            println!(
                "발견! [0x{:04X}] {} -> 인덱스: 0x{:02X}",
                feature_id, name, idx
            );

            let resp = send_hidpp(&device, idx, 0x01, &[0x00, 0x00, 0x00])
                .expect("배터리 데이터 조회 실패");

            println!("원시 응답: {:02X?}", resp);

            if feature_id == 0x1001 {
                let mv = u16::from_be_bytes([resp[4], resp[5]]);
                println!(
                    "=> 현재 배터리 전압: {} mV (상태 바이트: 0x{:02X})",
                    mv, resp[6]
                );
            } else if feature_id == 0x1000 {
                println!(
                    "=> 현재 배터리: {}% (상태 바이트: 0x{:02X})",
                    resp[4], resp[6]
                );
            }
        }
    }
}

/// 공통 HID++ 20바이트 패킷 송수신 함수
fn send_hidpp(
    device: &HidDevice,
    feature_index: u8,
    func_and_sw_id: u8,
    params: &[u8],
) -> Result<[u8; 20], HidError> {
    let mut req = [0u8; 20];
    req[0] = 0x11;
    req[1] = DEVICE_INDEX;
    req[2] = feature_index;
    req[3] = func_and_sw_id;

    for (i, &byte) in params.iter().enumerate() {
        req[4 + i] = byte;
    }

    device.write(&req)?;

    let mut resp = [0u8; 20];
    device.read_timeout(&mut resp, 1000)?;
    Ok(resp)
}

/// IRoot(0x00)에 질의해 특정 Feature ID의 동적 인덱스를 찾는 함수
fn get_feature_index(device: &HidDevice, feature_id: u16) -> Result<Option<u8>, HidError> {
    let high_byte = (feature_id >> 8) as u8;
    let low_byte = (feature_id & 0xFF) as u8;

    let resp = send_hidpp(device, 0x00, 0x01, &[high_byte, low_byte])?;

    if resp[4] == 0 {
        Ok(None)
    } else {
        Ok(Some(resp[4]))
    }
}
