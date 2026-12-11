//! CryoxideMC (iPhone): the preparer's Java, inside the app. A computer's preparer starts `java`
//! processes; iPhone apps can't start programs, so on iPhone each of those runs in the app's one
//! Java VM (OpenJDK Mobile's Zero interpreter, linked into the app: no JIT), through the small
//! `dev.cryoxide.prepare.Host` class. Every call goes to one thread of its own, which made the VM
//! and has the stack an interpreter needs.
//!
//! A CryoxideMC change to Horizon, under Horizon's licence (GNU LGPL v3 or later).
use crate::*;
use std::ffi::{CStr, CString, c_char, c_void};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Mutex, OnceLock};

/// What the app sets before preparing: the host's jar and the VM's options.
static SETTINGS: Mutex<Option<(String, Vec<String>)>> = Mutex::new(None);
static JAVA: OnceLock<Mutex<Sender<Job>>> = OnceLock::new();

struct Job {
    request: Vec<String>,
    cwd: Option<PathBuf>,
    reply: Sender<Result<(), String>>,
}

/// The app's settings: `host_jar` holds `dev.cryoxide.prepare.Host`; `options` are the VM's
/// (-Xmx, -Djava.io.tmpdir=...). Before the first Java call.
pub fn configure(host_jar: &str, options: Vec<String>) {
    *SETTINGS.lock().unwrap() = Some((host_jar.to_string(), options));
}

/// `java::find`/`find_runtime` on iPhone: the VM in the app. It has no compiler: the exporters
/// come compiled with the app (`<root>/exporters`).
pub fn jdk(compiler: bool) -> Result<java::Jdk, String> {
    if compiler {
        return Err("Compiling Java isn't possible on iPhone: CryoxideMC's exporters don't match this \
                    version (reinstall the app)"
            .into());
    }
    Ok(java::Jdk {
        javac: PathBuf::new(),
        java: PathBuf::from("Java in CryoxideMC"),
    })
}

/// `Jdk::java` on iPhone: `java <args>` with `cwd` as the working directory and output to `log`.
pub fn java(args: &[String], cwd: Option<&Path>, log: &fs::File) -> Result<(), String> {
    use std::os::fd::AsRawFd;
    let mut request = vec!["java".to_string(), format!("/dev/fd/{}", log.as_raw_fd())];
    request.extend(args.iter().cloned());
    call(request, cwd)
}

/// One request to the host (fields as `Host.call` reads them), in `cwd` if given.
pub(crate) fn call(request: Vec<String>, cwd: Option<&Path>) -> Result<(), String> {
    let (reply, answer) = channel();
    let sender = JAVA.get_or_init(|| Mutex::new(start()));
    sender
        .lock()
        .unwrap()
        .send(Job {
            request,
            cwd: cwd.map(Path::to_path_buf),
            reply,
        })
        .map_err(|_| "Java in CryoxideMC stopped".to_string())?;
    answer
        .recv()
        .unwrap_or_else(|_| Err("Java in CryoxideMC stopped".into()))
}

fn start() -> Sender<Job> {
    let (send, jobs) = channel::<Job>();
    std::thread::Builder::new()
        .name("cryoxide-java".into())
        .stack_size(16 << 20)
        .spawn(move || {
            let mut vm: Result<Vm, String> = Err("not started".into());
            let mut started = false;
            for job in jobs {
                if let Some(dir) = &job.cwd {
                    let _ = std::fs::create_dir_all(dir);
                    let _ = std::env::set_current_dir(dir);
                }
                if !started {
                    // Its working directory (user.dir) is the first call's: the scratch folder.
                    vm = Vm::create();
                    started = true;
                }
                let result = match &vm {
                    Ok(vm) => vm.call(&job.request),
                    Err(e) => Err(e.clone()),
                };
                let _ = job.reply.send(result);
            }
        })
        .expect("a thread for Java");
    send
}

// The few JNI functions used, by their index in the JNI function table (jni.h).
type JObject = *mut c_void;
const FIND_CLASS: usize = 6;
const EXCEPTION_DESCRIBE: usize = 16;
const EXCEPTION_CLEAR: usize = 17;
const DELETE_LOCAL_REF: usize = 23;
const GET_STATIC_METHOD_ID: usize = 113;
const CALL_STATIC_OBJECT_METHOD_A: usize = 116;
const NEW_STRING_UTF: usize = 167;
const GET_STRING_UTF_CHARS: usize = 169;
const RELEASE_STRING_UTF_CHARS: usize = 170;
const EXCEPTION_CHECK: usize = 228;
const JNI_VERSION_1_8: i32 = 0x0001_0008;

#[repr(C)]
struct VmOption {
    option_string: *mut c_char,
    extra_info: *mut c_void,
}

#[repr(C)]
struct VmInitArgs {
    version: i32,
    n_options: i32,
    options: *mut VmOption,
    ignore_unrecognized: u8,
}

unsafe extern "C" {
    /// ios-tools' symbol_keeper.cpp, built into libjvm: it refers to every class-library native,
    /// so the linker keeps them all for Java to find. (It also prints them, to stderr.)
    fn loadfunctions();
    fn JNI_CreateJavaVM(vm: *mut *mut c_void, env: *mut *mut c_void, args: *mut c_void) -> i32;
}

struct Vm {
    env: *mut c_void,
    host: JObject,
    method: *mut c_void,
}

impl Vm {
    /// Function `index` of the JNI table, as `F`.
    unsafe fn function<F: Copy>(&self, index: usize) -> F {
        // SAFETY: a JNIEnv points to a pointer to the function table; F is that entry's type.
        unsafe {
            let table = *(self.env as *const *const *const c_void);
            std::mem::transmute_copy(&*table.add(index))
        }
    }

    fn create() -> Result<Self, String> {
        let (host_jar, mut options) = SETTINGS
            .lock()
            .unwrap()
            .clone()
            .ok_or("CryoxideMC didn't set up Java")?;
        eprintln!("[jvm_ios] Vm::create host_jar={host_jar}");
        options.insert(0, format!("-Djava.class.path={host_jar}"));
        options.extend(
            [
                "-Xss4m",
                "-XX:+UseSerialGC",
                "-XX:MinHeapFreeRatio=10",
                "-XX:MaxHeapFreeRatio=20",
                "-XX:MaxMetaspaceSize=192m",
                "-XX:-UsePerfData",
                "-Djava.awt.headless=true",
                "-Dfile.encoding=UTF-8",
                "-Dstdout.encoding=UTF-8",
                "-Dlog4j2.disable.jmx=true",
            ]
            .map(String::from),
        );
        let strings: Vec<CString> = options
            .iter()
            .map(|o| CString::new(o.as_str()).map_err(|e| e.to_string()))
            .collect::<Result<_, _>>()?;
        let mut raw: Vec<VmOption> = strings
            .iter()
            .map(|s| VmOption {
                option_string: s.as_ptr() as *mut c_char,
                extra_info: std::ptr::null_mut(),
            })
            .collect();
        let mut args = VmInitArgs {
            version: JNI_VERSION_1_8,
            n_options: raw.len() as i32,
            options: raw.as_mut_ptr(),
            ignore_unrecognized: 1,
        };
        eprintln!("[jvm_ios] calling loadfunctions() with {} options", raw.len());
        // SAFETY: takes nothing, only prints.
        unsafe { loadfunctions() };
        eprintln!("[jvm_ios] calling JNI_CreateJavaVM");
        let mut vm = std::ptr::null_mut();
        let mut env = std::ptr::null_mut();
        // SAFETY: the arguments live until the call returns; the VM copies what it keeps.
        let status = unsafe {
            JNI_CreateJavaVM(&mut vm, &mut env, &mut args as *mut VmInitArgs as *mut c_void)
        };
        eprintln!("[jvm_ios] JNI_CreateJavaVM returned status={status} env_null={}", env.is_null());
        if status != 0 || env.is_null() {
            return Err(format!("Java couldn't start in CryoxideMC (JNI error {status})"));
        }
        let mut this = Self {
            env,
            host: std::ptr::null_mut(),
            method: std::ptr::null_mut(),
        };
        // SAFETY: JNI calls on the thread that created the VM, with valid arguments.
        unsafe {
            let find_class: unsafe extern "C" fn(*mut c_void, *const c_char) -> JObject =
                this.function(FIND_CLASS);
            this.host = find_class(env, c"dev/cryoxide/prepare/Host".as_ptr());
            this.exception("loading CryoxideMC's Java host")?;
            eprintln!("[jvm_ios] FindClass(dev/cryoxide/prepare/Host) ok");
            let get_static: unsafe extern "C" fn(
                *mut c_void,
                JObject,
                *const c_char,
                *const c_char,
            ) -> *mut c_void = this.function(GET_STATIC_METHOD_ID);
            this.method = get_static(
                env,
                this.host,
                c"call".as_ptr(),
                c"(Ljava/lang/String;)Ljava/lang/String;".as_ptr(),
            );
            this.exception("finding Host.call")?;
            eprintln!("[jvm_ios] GetStaticMethodID(Host.call) ok");
        }
        Ok(this)
    }

    /// A pending Java exception as an error (it goes to the log too).
    unsafe fn exception(&self, what: &str) -> Result<(), String> {
        // SAFETY: as in `create`.
        unsafe {
            let check: unsafe extern "C" fn(*mut c_void) -> u8 = self.function(EXCEPTION_CHECK);
            if check(self.env) == 0 {
                return Ok(());
            }
            let describe: unsafe extern "C" fn(*mut c_void) = self.function(EXCEPTION_DESCRIBE);
            let clear: unsafe extern "C" fn(*mut c_void) = self.function(EXCEPTION_CLEAR);
            describe(self.env);
            clear(self.env);
        }
        Err(format!("Java failed while {what}"))
    }

    fn call(&self, request: &[String]) -> Result<(), String> {
        if request.iter().any(|f| f.contains('\u{1f}') || f.contains('\0')) {
            return Err("a Java argument CryoxideMC can't pass".into());
        }
        let cmd = request.first().map(String::as_str).unwrap_or("?");
        let arg1 = request.get(1).map(String::as_str).unwrap_or("");
        eprintln!("[jvm_ios] Host.call({cmd}, {arg1}) starting");
        let joined = CString::new(request.join("\u{1f}")).map_err(|e| e.to_string())?;
        // SAFETY: as in `create`; the string from Java is released before its local ref.
        unsafe {
            let new_string: unsafe extern "C" fn(*mut c_void, *const c_char) -> JObject =
                self.function(NEW_STRING_UTF);
            let call: unsafe extern "C" fn(*mut c_void, JObject, *mut c_void, *const JObject) -> JObject =
                self.function(CALL_STATIC_OBJECT_METHOD_A);
            let chars: unsafe extern "C" fn(*mut c_void, JObject, *mut u8) -> *const c_char =
                self.function(GET_STRING_UTF_CHARS);
            let release: unsafe extern "C" fn(*mut c_void, JObject, *const c_char) =
                self.function(RELEASE_STRING_UTF_CHARS);
            let delete: unsafe extern "C" fn(*mut c_void, JObject) = self.function(DELETE_LOCAL_REF);
            let argument = new_string(self.env, joined.as_ptr());
            self.exception("passing a request to Java")?;
            let args = [argument];
            let reply = call(self.env, self.host, self.method, args.as_ptr());
            delete(self.env, argument);
            self.exception("running Java")?;
            if reply.is_null() {
                return Ok(());
            }
            let text = chars(self.env, reply, std::ptr::null_mut());
            let message = CStr::from_ptr(text).to_string_lossy().into_owned();
            release(self.env, reply, text);
            delete(self.env, reply);
            if message.is_empty() {
                Ok(())
            } else {
                Err(message)
            }
        }
    }
}
