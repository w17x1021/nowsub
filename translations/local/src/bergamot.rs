#[cfg(windows)]
fn main() -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    use libloading::os::windows::{
        Library, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR, LOAD_LIBRARY_SEARCH_SYSTEM32,
    };
    use serde_json::{json, Value};
    use std::{
        env,
        ffi::{c_char, c_int, c_void, CStr, CString},
        fs,
    };
    use tiny_http::{Header, Method, Response, Server};

    let args: Vec<_> = env::args().skip(1).collect();
    let [direction, port] = args.as_slice() else {
        return Err("usage: nowsub-translate-bergamot <zh-en|en-zh> <port>".into());
    };
    let (pair, target, vocabs, shared) = match direction.as_str() {
        "zh-en" => ("zhen", "en", "vocab.zhen.spm, vocab.zhen.spm", true),
        "en-zh" => ("enzh", "zh", "srcvocab.enzh.spm, trgvocab.enzh.spm", false),
        _ => return Err("unsupported direction".into()),
    };
    let port = port.parse::<u16>()?;
    if port == 0 {
        return Err("the translation service needs a fixed loopback port".into());
    }
    let server = Server::http(("127.0.0.1", port))?;
    let path = format!("/v1/translate/{target}");
    let config = format!(
        "relative-paths: true\nmodels: [model.{pair}.intgemm.alphas.bin]\n\
         vocabs: [{vocabs}]\nshortlist: [lex.50.50.{pair}.s2t.bin, {shared}]\n\
         beam-size: 1\nmini-batch-words: 256\nworkspace: 32\nmax-length-break: 128\n\
         max-length-factor: 2.0\nskip-cost: true\ncpu-threads: 1\nquiet: true\n\
         quiet-translation: true\ngemm-precision: int8shiftAlphaAll\n"
    );
    fs::write("decoder.yml", config)?;

    // Keep the native library and its model in this process so a decoder
    // failure can be handled by the existing translation service lifecycle.
    let library = unsafe {
        Library::load_with_flags(
            env::current_exe()?.with_file_name("bergamot.dll"),
            LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32,
        )?
    };
    let initialize = unsafe {
        library.get::<unsafe extern "C" fn(*const *const c_char, c_int) -> *mut c_void>(
            b"translator_initialize\0",
        )?
    };
    let translate = unsafe {
        library.get::<unsafe extern "C" fn(
            *mut c_void,
            *const *const c_char,
            usize,
            bool,
        ) -> *mut *const c_char>(b"translator_translate_multiple\0")?
    };
    let free_result = unsafe {
        library
            .get::<unsafe extern "C" fn(*mut *const c_char)>(b"translator_free_translations\0")?
    };
    let free_model =
        unsafe { library.get::<unsafe extern "C" fn(*mut c_void)>(b"translator_free\0")? };
    let model = unsafe { initialize(&c"decoder.yml".as_ptr(), 1) };
    if model.is_null() {
        return Err("could not load Bergamot model".into());
    }
    let health = Header::from_bytes("X-NowSub-Translation", direction.as_bytes()).unwrap();
    let content_type = Header::from_bytes("Content-Type", "application/json").unwrap();
    for mut request in server.incoming_requests() {
        if request.method() == &Method::Get && request.url() == "/health" {
            let _ = request.respond(Response::empty(200).with_header(health.clone()));
            continue;
        }
        if request.method() != &Method::Post || request.url() != path {
            let _ = request.respond(Response::empty(404));
            continue;
        }
        if !request.headers().iter().any(|header| {
            header.field.equiv("Content-Type") && header.value.as_str() == "application/json"
        }) {
            let _ = request.respond(Response::empty(415));
            continue;
        }
        let Some(length @ 1..=16384) = request.body_length() else {
            let _ = request.respond(Response::empty(400));
            continue;
        };
        let mut body = vec![0; length];
        let input = request
            .as_reader()
            .read_exact(&mut body)
            .ok()
            .and_then(|_| {
                let payload: Value = serde_json::from_slice(&body).ok()?;
                let text = payload.get("text")?.as_str()?.trim();
                (1..=1000).contains(&text.chars().count()).then_some(())?;
                CString::new(text).ok()
            });
        let Some(input) = input else {
            let _ = request.respond(Response::empty(400));
            continue;
        };
        let output = unsafe { translate(model, &input.as_ptr(), 1, false) };
        if output.is_null() {
            let _ = request.respond(Response::empty(422));
            continue;
        }
        let body = unsafe {
            let text = CStr::from_ptr(*output).to_string_lossy();
            let body = json!({"target_language": target, "translation": text.trim()}).to_string();
            free_result(output);
            body
        };
        let _ = request.respond(Response::from_string(body).with_header(content_type.clone()));
    }
    unsafe { free_model(model) };
    Ok(())
}

#[cfg(not(windows))]
fn main() {
    eprintln!("The bundled Bergamot runtime is available on Windows.");
    std::process::exit(1);
}
