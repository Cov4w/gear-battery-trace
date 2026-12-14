use hidapi::{HidApi, HidDevice, HidError};

const LOGITECH_VID: u16 = 0x046D;
const HIDPP_USAGE_PAGE: u16 = 0xFF00;
const HIDPP_LONG_USAGE: u16 = 0x0002;
const DEVICE_INDEX: u8 = 0x01;
const FEATURE_BATTERY_STATUS: u16 = 0x1000;

/// 외부(main, UI)에 전달할 배터리 정보 구조체
#[derive(Debug, Clone, Copy)]
pub struct BatteryInfo {
    pub percentage: u8,
    pub is_charging: bool,
}

/// 로지텍 마우스 통신을 담당하는 구조체
pub struct LogitechMouse {
    device: HidDevice,
    battery_feature_idx: u8, // 매번 찾지 않고 열어둘 때 1번만 저장해 둠
}

impl LogitechMouse {
    /// 생성자 역할: PID로 장치를 열고 배터리 기능 인덱스까지 미리 찾아둠
    pub fn open(api: &HidApi, pid: u16) -> Result<Self, String> {
        let device_info = api
            .device_list()
            .find(|d| {
                d.vendor_id() == LOGITECH_VID
                    && d.product_id() == pid
                    && d.usage_page() == HIDPP_USAGE_PAGE
                    && d.usage() == HIDPP_LONG_USAGE
            })
            .ok_or_else(|| format!("PID 0x{pid:04X} 수신기를 찾을 수 없습니다"))?;

        let device = device_info
            .open_device(api)
            .map_err(|e| format!("장치 열기 실패: {e}"))?;

        let battery_feature_idx = Self::find_feature_index(&device, FEATURE_BATTERY_STATUS)
            .map_err(|e| format!("Feature 조회 실패: {e}"))?
            .ok_or_else(|| "BatteryStatus(0x1000)를 지원하지 않는 기기입니다".to_string())?;

        Ok(Self {
            device,
            battery_feature_idx,
        })
    }

    /// 현재 배터리 잔량과 충전 상태를 읽어오는 메서드
    pub fn read_battery(&self) -> Result<BatteryInfo, HidError> {
        let resp = Self::send_hidpp(&self.device, self.battery_feature_idx, 0x01, &[0, 0, 0])?;

        Ok(BatteryInfo {
            percentage: resp[4],
            is_charging: resp[6] > 0,
        })
    }

    /// 내부 전용(private) 패킷 송수신 헬퍼 함수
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

    /// 내부 전용(private) Feature 인덱스 조회 함수
    fn find_feature_index(device: &HidDevice, feature_id: u16) -> Result<Option<u8>, HidError> {
        let high = (feature_id >> 8) as u8;
        let low = (feature_id & 0xFF) as u8;
        let resp = Self::send_hidpp(device, 0x00, 0x01, &[high, low])?;

        if resp[4] == 0 {
            Ok(None)
        } else {
            Ok(Some(resp[4]))
        }
    }
}
