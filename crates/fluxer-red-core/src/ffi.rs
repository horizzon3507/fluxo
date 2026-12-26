//! The C ABI of the Blood core. All `unsafe` code that calls it lives here.

use std::ffi::{CStr, c_char};

use crate::{CoreError, Focus};

#[cfg_attr(windows, link(name = "fluxer_red_blood", kind = "raw-dylib"))]
unsafe extern "C" {
    fn fluxer_red_read_envelope(
        frame: *const u8,
        frame_len: usize,
        numbers: *mut u64,
        numbers_len: usize,
        name: *mut u8,
        name_len: usize,
    ) -> i64;
    fn fluxer_red_gateway_new() -> u64;
    fn fluxer_red_gateway_drop(handle: u64);
    fn fluxer_red_gateway_receive(
        handle: u64,
        now: u64,
        frame: *const u8,
        frame_len: usize,
        interval: *mut u64,
        interval_len: usize,
    ) -> i64;
    fn fluxer_red_gateway_hail(
        handle: u64,
        token: *const u8,
        token_len: usize,
        os: *const u8,
        os_len: usize,
        out: *mut u8,
        out_len: usize,
    ) -> i64;
    fn fluxer_red_gateway_beat(handle: u64, asked: bool, out: *mut u8, out_len: usize) -> i64;
    fn fluxer_red_gateway_subscribe(
        last: *const u8,
        last_len: usize,
        last_list: *const u8,
        last_list_len: usize,
        open: *const u8,
        open_len: usize,
        open_list: *const u8,
        open_list_len: usize,
        pages: u64,
        sync: bool,
        out: *mut u8,
        out_len: usize,
    ) -> i64;
    fn fluxer_red_gateway_directory(handle: u64, now: u64, out: *mut u8, out_len: usize) -> i64;
    fn fluxer_red_gateway_notice(handle: u64, out: *mut u8, out_len: usize) -> i64;
    fn fluxer_red_gateway_members(handle: u64, out: *mut u8, out_len: usize) -> i64;
    fn fluxer_red_gateway_own(handle: u64, out: *mut u8, out_len: usize) -> i64;
    fn fluxer_red_gateway_presence(handle: u64, out: *mut u8, out_len: usize) -> i64;
    fn fluxer_red_gateway_close(handle: u64, code: u64) -> i64;
    fn fluxer_red_room_new(
        channel: *const u8,
        channel_len: usize,
        me: *const u8,
        me_len: usize,
    ) -> u64;
    fn fluxer_red_room_drop(handle: u64);
    fn fluxer_red_room_page(
        handle: u64,
        page: *const u8,
        page_len: usize,
        size: u64,
        older: bool,
    ) -> i64;
    fn fluxer_red_room_receive(handle: u64, frame: *const u8, frame_len: usize) -> i64;
    fn fluxer_red_room_typist(handle: u64, out: *mut u8, out_len: usize) -> i64;
    fn fluxer_red_room_read(handle: u64, out: *mut u8, out_len: usize) -> i64;
    fn blood_last_trap_code() -> i32;
    fn blood_last_trap_msg() -> *const c_char;
}

pub(crate) fn read_envelope(
    frame: &[u8],
    numbers: &mut [u64],
    name: &mut [u8],
) -> Result<i64, CoreError> {
    // SAFETY: each pointer comes with the length of its live slice, the `&mut` slices can't overlap
    // anything, and Blood keeps no pointer after the call.
    let result = unsafe {
        fluxer_red_read_envelope(
            frame.as_ptr(),
            frame.len(),
            numbers.as_mut_ptr(),
            numbers.len(),
            name.as_mut_ptr(),
            name.len(),
        )
    };
    check_trap()?;
    Ok(result)
}

/// A `Gateway` that lives in Blood. The key it was made with lets any thread use it, and `&mut`
/// keeps that to one at a time.
#[derive(Debug)]
pub(crate) struct Handle(u64);

impl Handle {
    pub fn new() -> Result<Self, CoreError> {
        // SAFETY: the call takes nothing and returns a number.
        let handle = unsafe { fluxer_red_gateway_new() };
        check_trap()?;
        if handle == 0 {
            return Err(CoreError::Full);
        }
        Ok(Self(handle))
    }

    pub fn receive(
        &mut self,
        now: u64,
        frame: &[u8],
        interval: &mut [u64],
    ) -> Result<i64, CoreError> {
        // SAFETY: as in `read_envelope`. Blood checks the handle.
        let result = unsafe {
            fluxer_red_gateway_receive(
                self.0,
                now,
                frame.as_ptr(),
                frame.len(),
                interval.as_mut_ptr(),
                interval.len(),
            )
        };
        check_trap()?;
        Ok(result)
    }

    pub fn hail(&mut self, token: &str, os: &str, out: &mut [u8]) -> Result<i64, CoreError> {
        // SAFETY: as in `receive`.
        let result = unsafe {
            fluxer_red_gateway_hail(
                self.0,
                token.as_ptr(),
                token.len(),
                os.as_ptr(),
                os.len(),
                out.as_mut_ptr(),
                out.len(),
            )
        };
        check_trap()?;
        Ok(result)
    }

    pub fn beat(&mut self, asked: bool, out: &mut [u8]) -> Result<i64, CoreError> {
        // SAFETY: as in `receive`.
        let result = unsafe { fluxer_red_gateway_beat(self.0, asked, out.as_mut_ptr(), out.len()) };
        check_trap()?;
        Ok(result)
    }

    pub fn directory(&mut self, now: u64, out: &mut [u8]) -> Result<i64, CoreError> {
        // SAFETY: as in `receive`.
        let result =
            unsafe { fluxer_red_gateway_directory(self.0, now, out.as_mut_ptr(), out.len()) };
        check_trap()?;
        Ok(result)
    }

    pub fn notice(&mut self, out: &mut [u8]) -> Result<i64, CoreError> {
        // SAFETY: as in `receive`.
        let result = unsafe { fluxer_red_gateway_notice(self.0, out.as_mut_ptr(), out.len()) };
        check_trap()?;
        Ok(result)
    }

    pub fn members(&mut self, out: &mut [u8]) -> Result<i64, CoreError> {
        // SAFETY: as in `receive`.
        let result = unsafe { fluxer_red_gateway_members(self.0, out.as_mut_ptr(), out.len()) };
        check_trap()?;
        Ok(result)
    }

    pub fn own(&mut self, out: &mut [u8]) -> Result<i64, CoreError> {
        // SAFETY: as in `receive`.
        let result = unsafe { fluxer_red_gateway_own(self.0, out.as_mut_ptr(), out.len()) };
        check_trap()?;
        Ok(result)
    }

    pub fn presence(&mut self, out: &mut [u8]) -> Result<i64, CoreError> {
        // SAFETY: as in `receive`.
        let result = unsafe { fluxer_red_gateway_presence(self.0, out.as_mut_ptr(), out.len()) };
        check_trap()?;
        Ok(result)
    }

    pub fn close(&mut self, code: u64) -> Result<i64, CoreError> {
        // SAFETY: the call takes two numbers, and Blood checks the handle.
        let result = unsafe { fluxer_red_gateway_close(self.0, code) };
        check_trap()?;
        Ok(result)
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: nothing uses the handle after this, and Blood ignores one it doesn't know.
        unsafe { fluxer_red_gateway_drop(self.0) };
    }
}

/// A `Room` that lives in Blood, under the same rules as `Handle`.
#[derive(Debug)]
pub(crate) struct RoomHandle(u64);

impl RoomHandle {
    pub fn new(channel: &str, me: &str) -> Result<Self, CoreError> {
        // SAFETY: as in `read_envelope`.
        let handle =
            unsafe { fluxer_red_room_new(channel.as_ptr(), channel.len(), me.as_ptr(), me.len()) };
        check_trap()?;
        if handle == 0 {
            return Err(CoreError::Full);
        }
        Ok(Self(handle))
    }

    pub fn page(&mut self, page: &str, size: u64, older: bool) -> Result<i64, CoreError> {
        // SAFETY: as in `Handle::receive`.
        let result =
            unsafe { fluxer_red_room_page(self.0, page.as_ptr(), page.len(), size, older) };
        check_trap()?;
        Ok(result)
    }

    pub fn receive(&mut self, frame: &str) -> Result<i64, CoreError> {
        // SAFETY: as in `Handle::receive`.
        let result = unsafe { fluxer_red_room_receive(self.0, frame.as_ptr(), frame.len()) };
        check_trap()?;
        Ok(result)
    }

    pub fn read(&mut self, out: &mut [u8]) -> Result<i64, CoreError> {
        // SAFETY: as in `Handle::receive`.
        let result = unsafe { fluxer_red_room_read(self.0, out.as_mut_ptr(), out.len()) };
        check_trap()?;
        Ok(result)
    }

    pub fn typist(&mut self, out: &mut [u8]) -> Result<i64, CoreError> {
        // SAFETY: as in `Handle::receive`.
        let result = unsafe { fluxer_red_room_typist(self.0, out.as_mut_ptr(), out.len()) };
        check_trap()?;
        Ok(result)
    }
}

impl Drop for RoomHandle {
    fn drop(&mut self) {
        // SAFETY: as in `Handle`.
        unsafe { fluxer_red_room_drop(self.0) };
    }
}

/// A trap makes the call return zero, so this has to run right after each call, on its thread.
fn check_trap() -> Result<(), CoreError> {
    // SAFETY: both functions only read this thread's trap record.
    let code = unsafe { blood_last_trap_code() };
    if code == 0 {
        return Ok(());
    }
    let message = unsafe { blood_last_trap_msg() };
    let message = if message.is_null() {
        String::new()
    } else {
        // SAFETY: a non-null message is a C string that lives until this thread's next call.
        unsafe { CStr::from_ptr(message) }
            .to_string_lossy()
            .into_owned()
    };
    Err(CoreError::Trap { code, message })
}

pub fn subscribe(last: &Focus, open: &Focus, sync: bool, out: &mut [u8]) -> Result<i64, CoreError> {
    // SAFETY: each pointer goes with the length of the slice it comes from, and Blood only keeps
    // them for the call.
    let result = unsafe {
        fluxer_red_gateway_subscribe(
            last.community.as_ptr(),
            last.community.len(),
            last.list.as_ptr(),
            last.list.len(),
            open.community.as_ptr(),
            open.community.len(),
            open.list.as_ptr(),
            open.list.len(),
            open.pages,
            sync,
            out.as_mut_ptr(),
            out.len(),
        )
    };
    check_trap()?;
    Ok(result)
}
