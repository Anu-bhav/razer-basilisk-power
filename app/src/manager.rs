use hidapi::HidApi;
use log::{debug, warn};
use std::collections::{HashMap, HashSet};

use crate::controller::DeviceController;
use crate::devices::{DeviceInfo, RAZER_DEVICE_LIST, RAZER_MOUSE_DOCK_PRO};

pub struct DeviceManager {
    api: Option<HidApi>,
    device_controllers: Vec<DeviceController>,
    /// Controllers whose last command failed; reopened on the next fetch
    /// (the device may have been re-plugged between polls).
    stale: HashSet<u16>,
}

impl DeviceManager {
    pub fn new() -> Self {
        Self {
            api: None,
            device_controllers: Vec::new(),
            stale: HashSet::new(),
        }
    }

    /// The open controller for a PID, if the device is present.
    ///
    /// The tray already holds a handle per device for battery polling. LED
    /// writes must reuse it: opening a second handle to the same HID device
    /// while the tray is running makes the writes land on a handle the dock
    /// does not act on.
    pub fn controller(&self, pid: u16) -> Option<&DeviceController> {
        self.device_controllers
            .iter()
            .find(|controller| controller.pid == pid)
    }

    /// The controller to talk to for an LED target: the mouse's own PID when
    /// it is plugged in, otherwise the dock that relays to it.
    pub fn led_controller(&self, target: crate::led::Target) -> Option<&DeviceController> {
        use crate::led::Target;
        match target {
            Target::Dock => self.controller(crate::devices::RAZER_MOUSE_DOCK_PRO.pid),
            Target::Mouse => [0x00AAu16, 0x00AB]
                .into_iter()
                .find_map(|pid| self.controller(pid))
                .or_else(|| self.controller(crate::devices::RAZER_MOUSE_DOCK_PRO.pid)),
        }
    }

    /// Close every open handle and rebuild the device list on the next fetch.
    ///
    /// A controller can keep a handle that the device no longer honours after
    /// it re-enumerates (dock replugged, mouse re-paired). Dropping the API
    /// and the controllers is the only reliable way to pick up the new paths.
    pub fn reset(&mut self) {
        self.device_controllers.clear();
        self.stale.clear();
        self.api = None;
    }

    pub fn fetch_devices(&mut self) -> (Vec<u32>, Vec<u32>) {
        if self.api.is_none() {
            self.api = HidApi::new()
                .inspect_err(|e| warn!("Failed to initialize HID API: {e}"))
                .ok();
        }
        let Some(api) = self.api.as_mut() else {
            return (vec![], vec![]);
        };

        if let Err(e) = api.refresh_devices() {
            warn!("Failed to refresh device list: {:?}", e);
        }

        let old_ids: HashSet<u32> = self
            .device_controllers
            .iter()
            .map(|c| c.pid as u32)
            .collect();

        // Reuse already-open handles; only open devices that are new or stale.
        let mut existing: HashMap<u16, DeviceController> = self
            .device_controllers
            .drain(..)
            .filter(|c| !self.stale.contains(&c.pid))
            .map(|c| (c.pid, c))
            .collect();
        self.stale.clear();

        let mut new_controllers: Vec<DeviceController> = Vec::new();
        for (device, path) in Self::matching_devices(api) {
            if new_controllers.iter().any(|c| c.pid == device.pid) {
                continue;
            }
            if let Some(controller) = existing.remove(&device.pid) {
                new_controllers.push(controller);
                continue;
            }
            match DeviceController::new(api, device.name.to_owned(), device.pid, path) {
                Ok(controller) => new_controllers.push(controller),
                Err(err) => warn!("Failed to create device controller: {:?}", err),
            }
        }

        let new_ids: HashSet<u32> = new_controllers.iter().map(|c| c.pid as u32).collect();

        let removed_devices: Vec<u32> = old_ids.difference(&new_ids).cloned().collect();
        let connected_devices: Vec<u32> = new_ids.difference(&old_ids).cloned().collect();

        self.device_controllers = new_controllers;

        (removed_devices, connected_devices)
    }

    pub fn get_device_name(&self, id: u32) -> Option<String> {
        self.device_controllers
            .iter()
            .find(|c| c.pid as u32 == id)
            .map(|c| c.name.clone())
    }

    pub fn get_device_battery_level(&mut self, id: u32) -> Option<i32> {
        let controller = self
            .device_controllers
            .iter()
            .find(|c| c.pid as u32 == id)?;

        match controller.get_battery_level() {
            Ok(level) => Some(level),
            Err(err) => {
                // Routine while the mouse sleeps; the tray logs one line per
                // stale transition instead. A device that never recovers is
                // still announced there and by the "Device removed" path.
                debug!("Failed to get battery level: {:?}", err);
                self.stale.insert(controller.pid);
                None
            }
        }
    }

    pub fn is_device_charging(&mut self, id: u32) -> Option<bool> {
        let controller = self
            .device_controllers
            .iter()
            .find(|c| c.pid as u32 == id)?;

        if controller.swappable_battery {
            return Some(false);
        }

        match controller.get_charging_status() {
            Ok(status) => Some(status),
            Err(err) => {
                debug!("Failed to get charging status: {:?}", err);
                self.stale.insert(controller.pid);
                None
            }
        }
    }

    /// Ask the Mouse Dock Pro whether its RF link to the paired mouse is up.
    ///
    /// Returns `None` when the device is not the dock (or its handle is not
    /// open). A heartbeat failure marks the handle stale so the next fetch
    /// reopens it; a "link down" answer is a healthy handle and does not.
    pub fn dock_link_state(&mut self, id: u32) -> Option<Result<bool, Box<dyn std::error::Error>>> {
        let pid = self
            .device_controllers
            .iter()
            .find(|controller| controller.pid as u32 == id)?
            .pid;
        if pid != RAZER_MOUSE_DOCK_PRO.pid {
            return None;
        }

        let result = self
            .device_controllers
            .iter()
            .find(|controller| controller.pid == pid)?
            .dock_link_state();
        if result.is_err() {
            self.stale.insert(pid);
        }
        Some(result)
    }

    /// Ask only for the charging flag on the fast loop.
    ///
    /// Unlike `is_device_charging`, a failed probe does not mark the
    /// controller stale: the relay can be briefly busy while the mouse is
    /// charging, and a full battery read will repair the state anyway.
    pub fn probe_charging(&self, id: u32) -> Option<bool> {
        let controller = self
            .device_controllers
            .iter()
            .find(|c| c.pid as u32 == id)?;

        if controller.swappable_battery {
            return Some(false);
        }

        match controller.probe_charging_status() {
            Ok(status) => Some(status),
            Err(err) => {
                debug!("Fast charging probe failed: {:?}", err);
                None
            }
        }
    }

    /// Read the device's firmware power-save timeout, in seconds.
    ///
    /// A failure does not mark the handle stale: the mouse just answered a
    /// full battery read, so an error here usually means the model does not
    /// implement the command, not that the relay is wedged.
    pub fn get_idle_time(&self, id: u32) -> Option<Result<u16, Box<dyn std::error::Error>>> {
        let controller = self
            .device_controllers
            .iter()
            .find(|c| c.pid as u32 == id)?;
        Some(controller.get_idle_time())
    }

    /// Set the device's firmware power-save timeout, in seconds (60-900).
    ///
    /// Like [`Self::get_idle_time`], this never marks the controller stale on
    /// failure; the caller treats it as best-effort.
    pub fn set_idle_time(
        &self,
        id: u32,
        seconds: u16,
    ) -> Option<Result<(), Box<dyn std::error::Error>>> {
        let controller = self
            .device_controllers
            .iter()
            .find(|c| c.pid as u32 == id)?;
        Some(controller.set_idle_time(seconds))
    }

    fn matching_devices(api: &HidApi) -> Vec<(&'static DeviceInfo, String)> {
        let razer_devices: HashMap<(u16, u16), &'static DeviceInfo> = RAZER_DEVICE_LIST
            .iter()
            .map(|d| ((d.vid, d.pid), d))
            .collect();

        api.device_list()
            .filter_map(|hid_device| {
                let device =
                    razer_devices.get(&(hid_device.vendor_id(), hid_device.product_id()))?;
                if hid_device.interface_number() != device.interface.into() {
                    return None;
                }
                if cfg!(target_os = "windows")
                    && (hid_device.usage_page() != device.usage_page
                        || hid_device.usage() != device.usage)
                {
                    return None;
                }
                Some((*device, hid_device.path().to_string_lossy().into_owned()))
            })
            .collect()
    }
}
