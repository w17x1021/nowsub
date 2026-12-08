use nowsub_module_api::{
    Block, Bytes, Changed, Device, Emit, Handle, InputApi, InputWatchApi, ABI,
};
use std::{
    ffi::{c_char, CStr, CString},
    mem::size_of,
    ptr,
    thread,
    time::{Duration, Instant},
};

const RATE: u32 = 16000;
const FRAMES: usize = 320;
const DISCONTINUITY: u32 = 4;

#[repr(C)]
struct Format {
    rate: u32,
    channels: u32,
    sample_type: u32,
    valid_bits: u32,
}

#[repr(C)]
struct ReadResult {
    frames: u32,
    flags: u32,
    format: Format,
    generation: u64,
}

#[repr(C)]
struct Alias {
    name: [c_char; 65],
    alias: [c_char; 1025],
}

extern "C" {
    fn aud_io_receiver_open(name: *const c_char, format: *const Format, output: *mut Handle)
        -> i32;
    fn aud_io_receiver_close(receiver: Handle);
    fn aud_io_receiver_read(receiver: Handle, pcm: *mut f32, bytes: u64, frames: u32)
        -> ReadResult;
    fn aud_io_list_source_aliases(
        callback: unsafe extern "C" fn(Handle, *const Alias, u32),
        context: Handle,
    ) -> i32;
    fn aud_io_watch_source_aliases(
        callback: unsafe extern "C" fn(Handle, *const Alias, u32),
        context: Handle,
        output: *mut Handle,
    ) -> i32;
    fn aud_io_watch_close(watch: Handle);
}

struct Watch {
    sdk: Handle,
    _callback: Box<Callback>,
}

struct Callback {
    context: Handle,
    changed: Changed,
}

unsafe extern "C" fn discovered(context: Handle, _: *const Alias, _: u32) {
    let watch = &*context.cast::<Callback>();
    (watch.changed)(watch.context);
}

unsafe extern "C" fn watch_open(changed: Changed, context: Handle) -> Handle {
    let mut callback = Box::new(Callback { context, changed });
    let watch_context = (&mut *callback as *mut Callback).cast();
    let mut sdk = ptr::null_mut();
    if aud_io_watch_source_aliases(discovered, watch_context, &mut sdk) != 0 {
        return ptr::null_mut();
    }
    Box::into_raw(Box::new(Watch {
        sdk,
        _callback: callback,
    }))
    .cast()
}

unsafe extern "C" fn watch_close(watch: Handle) {
    let watch = Box::from_raw(watch.cast::<Watch>());
    aud_io_watch_close(watch.sdk);
}

struct Stream {
    receiver: Handle,
    name: String,
    samples: [f32; FRAMES],
    discontinuity: bool,
}

unsafe extern "C" fn list(emit: Device, context: Handle) -> i32 {
    struct List {
        emit: Device,
        context: Handle,
    }
    unsafe extern "C" fn collect(context: Handle, items: *const Alias, count: u32) {
        let list = &*context.cast::<List>();
        for index in 0..count as usize {
            let item = &*items.add(index);
            let Ok(name) = CStr::from_ptr(item.name.as_ptr()).to_str() else { continue };
            let alias = CStr::from_ptr(item.alias.as_ptr()).to_str().unwrap_or("").trim();
            let label = if alias.is_empty() || alias == name {
                format!("Aud-IO · {name}")
            } else {
                format!("Aud-IO · {alias} ({name})")
            };
            (list.emit)(
                list.context,
                Bytes::borrowed(name.as_bytes()),
                Bytes::borrowed(label.as_bytes()),
            );
        }
    }
    let mut list = List { emit, context };
    if aud_io_list_source_aliases(collect, (&mut list as *mut List).cast()) == 0 { 1 } else { -1 }
}

unsafe extern "C" fn open(config: Bytes) -> Handle {
    let Ok(name) = config.text() else {
        return ptr::null_mut();
    };
    let Ok(selector) = CString::new(name) else {
        return ptr::null_mut();
    };
    let mut receiver = ptr::null_mut();
    let format = Format {
        rate: RATE,
        channels: 1,
        sample_type: 4,
        valid_bits: 0,
    };
    if aud_io_receiver_open(selector.as_ptr(), &format, &mut receiver) != 0 {
        return ptr::null_mut();
    }
    Box::into_raw(Box::new(Stream {
        receiver,
        name: name.into(),
        samples: [0.0; FRAMES],
        discontinuity: false,
    }))
    .cast()
}

unsafe extern "C" fn close(stream: Handle) {
    let stream = Box::from_raw(stream.cast::<Stream>());
    aud_io_receiver_close(stream.receiver);
}

unsafe extern "C" fn name(stream: Handle, emit: Emit, context: Handle) {
    emit(
        context,
        Bytes::borrowed((*stream.cast::<Stream>()).name.as_bytes()),
    );
}

unsafe extern "C" fn read(stream: Handle, timeout_ms: u32, output: *mut Block) -> i32 {
    let stream = &mut *stream.cast::<Stream>();
    let deadline = Instant::now() + Duration::from_millis(timeout_ms.into());
    loop {
        let result = aud_io_receiver_read(
            stream.receiver,
            stream.samples.as_mut_ptr(),
            size_of::<[f32; FRAMES]>() as u64,
            FRAMES as u32,
        );
        stream.discontinuity |= result.flags & DISCONTINUITY != 0;
        // 只消费实际收到的 PCM，SDK 的补零不进入识别时间线。
        if result.frames > 0 {
            ptr::write(
                output,
                Block {
                    samples: stream.samples.as_ptr(),
                    frames: result.frames as usize,
                    sample_rate: RATE as i32,
                    discontinuity: std::mem::take(&mut stream.discontinuity).into(),
                },
            );
            return 1;
        }
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return 0;
        }
        thread::sleep(remaining.min(Duration::from_millis(5)));
    }
}

static INPUT: InputApi = InputApi {
    size: size_of::<InputApi>(),
    abi: ABI,
    list: Some(list),
    open,
    close,
    name,
    read,
};
static WATCH: InputWatchApi = InputWatchApi {
    size: size_of::<InputWatchApi>(),
    abi: ABI,
    open: watch_open,
    close: watch_close,
};

#[no_mangle]
pub extern "C" fn nowsub_input_v1() -> *const InputApi {
    &INPUT
}

#[no_mangle]
pub extern "C" fn nowsub_input_watch_v1() -> *const InputWatchApi {
    &WATCH
}
