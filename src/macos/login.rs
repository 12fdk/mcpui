//! "Launch at login" via SMAppService (macOS 13+). Only works from an installed,
//! signed MCPUI.app.

use objc2_service_management::{SMAppService, SMAppServiceStatus};

pub fn enabled() -> bool {
    unsafe { SMAppService::mainAppService().status() == SMAppServiceStatus::Enabled }
}

pub fn set_enabled(on: bool) -> Result<(), String> {
    let service = unsafe { SMAppService::mainAppService() };
    let result = unsafe {
        if on {
            service.registerAndReturnError()
        } else {
            service.unregisterAndReturnError()
        }
    };
    result.map_err(|e| e.localizedDescription().to_string())
}
