mod logitech; // src/logitech.rs 파일을 모듈로 불러오기

use hidapi::HidApi;
use logitech::LogitechMouse;

const TARGET_PID: u16 = 0xC53F;

fn main() {
    let api = HidApi::new().expect("HidApi 초기화 실패");

    let mouse = LogitechMouse::open(&api, TARGET_PID).expect("마우스 연결 실패");
    let info = mouse.read_battery().expect("배터리 읽기 실패");

    println!(
        "현재 배터리: {}% (충전 중: {})",
        info.percentage, info.is_charging
    );
}
