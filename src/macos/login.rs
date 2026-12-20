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
    result.map_err(|e| e.localizedDescription().to_string())?;
    // register can succeed while the user has MCPUI switched off in Login Items;
    // the checkbox would then flip back with no explanation.
    if on && unsafe { service.status() } == SMAppServiceStatus::RequiresApproval {
        unsafe { SMAppService::openSystemSettingsLoginItems() };
        return Err("allow MCPUI in System Settings › General › Login Items".into());
    }
    Ok(())
}
