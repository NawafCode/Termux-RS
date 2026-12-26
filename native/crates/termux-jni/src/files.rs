//! JNI bindings of `com.termux.shared.jni.FilesJni`.

use std::ptr;

use jni::objects::{JByteBuffer, JClass, JObject, JObjectArray, JString, JValue};
use jni::sys::{jboolean, jint, jlong, jobjectArray, jsize, jstring};
use jni::JNIEnv;

use termux_app::bootstrap::{self, Failure};
use termux_app::file_names;
use termux_app::files::{self, paths, Copy, Exception, FileError, Files, Host, Log, Permissions};
use termux_app::results::{self, CommandResult};

use crate::settings::optional_text;
use crate::text_utils::{guarded, new_string, text_argument};

/// Reads paths. Null elements never match a file and are left out.
fn read_paths(env: &mut JNIEnv, array: &JObjectArray) -> Result<Vec<String>, String> {
    if array.as_raw().is_null() {
        return Ok(Vec::new());
    }
    let length = env
        .get_array_length(array)
        .map_err(|error| error.to_string())?;
    let mut paths = Vec::with_capacity(length as usize);
    for index in 0..length {
        let element = env
            .get_object_array_element(array, index)
            .map_err(|error| error.to_string())?;
        let element = JString::from(element);
        paths.extend(optional_text(env, &element)?);
        let _ = env.delete_local_ref(element);
    }
    Ok(paths)
}

/// Logs through the Java class, which knows the log level of the app.
struct JavaHost<'a, 'local> {
    env: &'a mut JNIEnv<'local>,
    class: &'a JClass<'local>,
    /// An `IOFileFilter` or null.
    directory_filter: Option<&'a JObject<'local>>,
}

impl JavaHost<'_, '_> {
    fn call_log(&mut self, method: &str, message: &str) -> jni::errors::Result<()> {
        let message = self.env.new_string(message)?;
        self.env.call_static_method(
            self.class,
            method,
            "(Ljava/lang/String;)V",
            &[JValue::Object(&message)],
        )?;
        // An operation on many files must not fill the table of local references.
        self.env.delete_local_ref(message)
    }

    fn call_filter(&mut self, path: &str) -> jni::errors::Result<bool> {
        let Some(filter) = self.directory_filter else {
            return Ok(false);
        };
        let path = self.env.new_string(path)?;
        let accepted = self.env.call_static_method(
            self.class,
            "acceptsDirectory",
            "(Lorg/apache/commons/io/filefilter/IOFileFilter;Ljava/lang/String;)Z",
            &[JValue::Object(filter), JValue::Object(&path)],
        )?;
        self.env.delete_local_ref(path)?;
        accepted.z()
    }
}

impl Host for JavaHost<'_, '_> {
    fn log(&mut self, message: Log) {
        let result = match message {
            Log::Verbose(message) => self.call_log("logVerbose", &message),
            Log::Error(message) => self.call_log("logError", &message),
            Log::UntaggedError(message) => self.call_log("logUntaggedError", &message),
        };
        if result.is_err() {
            // A failure to log must not stop an operation half way.
            let _ = self.env.exception_clear();
        }
    }

    fn accepts_directory(&mut self, path: &str) -> Option<bool> {
        // An exception of the filter stays pending, so that the caller in Java gets it.
        self.call_filter(path).ok()
    }
}

/// Returns the type, code, message and label of the error, followed by the class and
/// message of the exception and of those behind it.
fn error_to_java(env: &mut JNIEnv, error: &FileError) -> jni::errors::Result<jobjectArray> {
    let code = error.code.to_string();
    let mut texts = vec![
        Some(error.kind),
        Some(&code),
        Some(&error.message),
        error.label.as_deref(),
    ];
    if let Some(exception) = &error.exception {
        let all = std::iter::once(exception.as_ref()).chain(&exception.suppressed);
        texts.extend(
            all.flat_map(|Exception { class, message, .. }| [Some(*class), Some(message.as_str())]),
        );
    }
    texts_to_java(env, texts)
}

fn texts_to_java(env: &mut JNIEnv, texts: Vec<Option<&str>>) -> jni::errors::Result<jobjectArray> {
    let array = env.new_object_array(texts.len() as jsize, "java/lang/String", JObject::null())?;
    for (index, text) in texts.into_iter().enumerate() {
        if let Some(text) = text {
            let text = env.new_string(text)?;
            env.set_object_array_element(&array, index as jsize, &text)?;
            env.delete_local_ref(text)?;
        }
    }
    Ok(array.into_raw())
}

/// Runs an operation and returns its error for Java, or null.
///
/// `read` reads the arguments and returns the operation.
fn operation<'local, F>(
    env: &mut JNIEnv<'local>,
    class: &JClass<'local>,
    directory_filter: Option<&JObject<'local>>,
    read: impl FnOnce(&mut JNIEnv<'local>) -> Result<F, String>,
) -> jobjectArray
where
    F: FnOnce(&mut Files) -> Result<(), FileError>,
{
    guarded(env, ptr::null_mut(), |env| {
        let run = read(env)?;
        let mut host = JavaHost {
            env,
            class,
            directory_filter: directory_filter.filter(|filter| !filter.as_raw().is_null()),
        };
        match run(&mut Files::new(&mut host)) {
            Ok(()) => Ok(ptr::null_mut()),
            Err(error) => error_to_java(env, &error).map_err(|error| error.to_string()),
        }
    })
}

fn permissions(
    check: &Option<String>,
    set: jboolean,
    set_missing_only: jboolean,
) -> Permissions<'_> {
    Permissions {
        check: check.as_deref(),
        set: set != 0,
        set_missing_only: set_missing_only != 0,
    }
}

#[no_mangle]
pub extern "system" fn Java_com_termux_shared_jni_FilesJni_fileType<'local>(
    mut env: JNIEnv<'local>,
    class: JClass<'local>,
    path: JString<'local>,
    follow_links: jboolean,
) -> jint {
    guarded(&mut env, file_names::NO_EXIST, |env| {
        let path = optional_text(env, &path)?.unwrap_or_default();
        let mut host = JavaHost {
            env,
            class: &class,
            directory_filter: None,
        };
        Ok(files::file_type(&mut host, &path, follow_links != 0))
    })
}

#[no_mangle]
pub extern "system" fn Java_com_termux_shared_jni_FilesJni_fileTypeNames<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    flags: jint,
) -> jstring {
    guarded(&mut env, ptr::null_mut(), |env| {
        new_string(env, &file_names::file_type_names(flags.into())?)
    })
}

#[no_mangle]
pub extern "system" fn Java_com_termux_shared_jni_FilesJni_normalizePath<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    path: JString<'local>,
) -> jstring {
    guarded(&mut env, ptr::null_mut(), |env| {
        let path = text_argument(env, &path)?;
        new_string(env, &file_names::normalize_path(path)?)
    })
}

#[no_mangle]
pub extern "system" fn Java_com_termux_shared_jni_FilesJni_sanitizeFileName<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    name: JString<'local>,
    whitespace: jboolean,
) -> jstring {
    guarded(&mut env, ptr::null_mut(), |env| {
        let name = text_argument(env, &name)?;
        new_string(env, &file_names::sanitize_file_name(name, whitespace != 0)?)
    })
}

#[no_mangle]
pub extern "system" fn Java_com_termux_shared_jni_FilesJni_isPermissionText<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    text: JString<'local>,
) -> jboolean {
    guarded(&mut env, 0, |env| {
        let text = text_argument(env, &text)?;
        Ok(file_names::is_permission_text(&text).into())
    })
}

#[no_mangle]
pub extern "system" fn Java_com_termux_shared_jni_FilesJni_canonicalPath<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    path: JString<'local>,
    prefix: JString<'local>,
) -> jstring {
    guarded(&mut env, ptr::null_mut(), |env| {
        let path = text_argument(env, &path)?;
        let prefix = optional_text(env, &prefix)?;
        new_string(env, &paths::canonical_path(&path, prefix.as_deref()))
    })
}

#[no_mangle]
pub extern "system" fn Java_com_termux_shared_jni_FilesJni_isPathInDirectories<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    path: JString<'local>,
    directories: JObjectArray<'local>,
    ensure_under: jboolean,
) -> jboolean {
    guarded(&mut env, 0, |env| {
        let path = text_argument(env, &path)?;
        let directories = read_paths(env, &directories)?;
        let found = paths::is_path_in_directories(&path, &directories, ensure_under != 0);
        Ok(found.into())
    })
}

#[no_mangle]
pub extern "system" fn Java_com_termux_shared_jni_FilesJni_hasOtherFiles<'local>(
    mut env: JNIEnv<'local>,
    class: JClass<'local>,
    paths: JObjectArray<'local>,
    ignored: JObjectArray<'local>,
) -> jboolean {
    guarded(&mut env, 0, |env| {
        let paths = read_paths(env, &paths)?;
        let ignored = read_paths(env, &ignored)?;
        let mut host = JavaHost {
            env,
            class: &class,
            directory_filter: None,
        };
        Ok(Files::new(&mut host)
            .has_other_files(&paths, &ignored)
            .into())
    })
}

#[no_mangle]
pub extern "system" fn Java_com_termux_shared_jni_FilesJni_checkDirectoryIsEmpty<'local>(
    mut env: JNIEnv<'local>,
    class: JClass<'local>,
    label: JString<'local>,
    path: JString<'local>,
    ignored: JObjectArray<'local>,
    ignore_missing: jboolean,
) -> jobjectArray {
    operation(&mut env, &class, None, |env| {
        let label = optional_text(env, &label)?;
        let path = optional_text(env, &path)?;
        let ignored = read_paths(env, &ignored)?;
        Ok(move |files: &mut Files| {
            files.check_directory_is_empty(
                label.as_deref(),
                path.as_deref(),
                &ignored,
                ignore_missing != 0,
            )
        })
    })
}

#[no_mangle]
pub extern "system" fn Java_com_termux_shared_jni_FilesJni_checkRegularFile<'local>(
    mut env: JNIEnv<'local>,
    class: JClass<'local>,
    label: JString<'local>,
    path: JString<'local>,
    parent: JString<'local>,
    check: JString<'local>,
    set: jboolean,
    set_missing_only: jboolean,
    ignore_errors_under_parent: jboolean,
) -> jobjectArray {
    operation(&mut env, &class, None, |env| {
        let label = optional_text(env, &label)?;
        let path = optional_text(env, &path)?;
        let parent = optional_text(env, &parent)?;
        let check = optional_text(env, &check)?;
        Ok(move |files: &mut Files| {
            files.check_regular_file(
                label.as_deref(),
                path.as_deref(),
                parent.as_deref(),
                permissions(&check, set, set_missing_only),
                ignore_errors_under_parent != 0,
            )
        })
    })
}

#[no_mangle]
pub extern "system" fn Java_com_termux_shared_jni_FilesJni_checkDirectory<'local>(
    mut env: JNIEnv<'local>,
    class: JClass<'local>,
    label: JString<'local>,
    path: JString<'local>,
    parent: JString<'local>,
    create: jboolean,
    check: JString<'local>,
    set: jboolean,
    set_missing_only: jboolean,
    ignore_errors_in_parent: jboolean,
    ignore_not_executable: jboolean,
) -> jobjectArray {
    operation(&mut env, &class, None, |env| {
        let label = optional_text(env, &label)?;
        let path = optional_text(env, &path)?;
        let parent = optional_text(env, &parent)?;
        let check = optional_text(env, &check)?;
        Ok(move |files: &mut Files| {
            files.check_directory(
                label.as_deref(),
                path.as_deref(),
                parent.as_deref(),
                create != 0,
                permissions(&check, set, set_missing_only),
                ignore_errors_in_parent != 0,
                ignore_not_executable != 0,
            )
        })
    })
}

#[no_mangle]
pub extern "system" fn Java_com_termux_shared_jni_FilesJni_createRegularFile<'local>(
    mut env: JNIEnv<'local>,
    class: JClass<'local>,
    label: JString<'local>,
    path: JString<'local>,
    check: JString<'local>,
    set: jboolean,
    set_missing_only: jboolean,
) -> jobjectArray {
    operation(&mut env, &class, None, |env| {
        let label = optional_text(env, &label)?;
        let path = optional_text(env, &path)?;
        let check = optional_text(env, &check)?;
        Ok(move |files: &mut Files| {
            files.create_regular_file(
                label.as_deref(),
                path.as_deref(),
                permissions(&check, set, set_missing_only),
            )
        })
    })
}

#[no_mangle]
pub extern "system" fn Java_com_termux_shared_jni_FilesJni_createParentDirectory<'local>(
    mut env: JNIEnv<'local>,
    class: JClass<'local>,
    label: JString<'local>,
    path: JString<'local>,
) -> jobjectArray {
    operation(&mut env, &class, None, |env| {
        let label = optional_text(env, &label)?;
        let path = optional_text(env, &path)?;
        Ok(move |files: &mut Files| {
            files.create_parent_directory(label.as_deref(), path.as_deref())
        })
    })
}

#[no_mangle]
pub extern "system" fn Java_com_termux_shared_jni_FilesJni_createSymlink<'local>(
    mut env: JNIEnv<'local>,
    class: JClass<'local>,
    label: JString<'local>,
    target: JString<'local>,
    destination: JString<'local>,
    allow_dangling: jboolean,
    overwrite: jboolean,
    overwrite_links_only: jboolean,
) -> jobjectArray {
    operation(&mut env, &class, None, |env| {
        let label = optional_text(env, &label)?;
        let target = optional_text(env, &target)?;
        let destination = optional_text(env, &destination)?;
        Ok(move |files: &mut Files| {
            files.create_symlink(
                label.as_deref(),
                target.as_deref(),
                destination.as_deref(),
                allow_dangling != 0,
                overwrite != 0,
                overwrite_links_only != 0,
            )
        })
    })
}

#[no_mangle]
pub extern "system" fn Java_com_termux_shared_jni_FilesJni_copyOrMove<'local>(
    mut env: JNIEnv<'local>,
    class: JClass<'local>,
    label: JString<'local>,
    source: JString<'local>,
    destination: JString<'local>,
    move_file: jboolean,
    ignore_missing_source: jboolean,
    allowed_types: jint,
    overwrite: jboolean,
    overwrite_same_type_only: jboolean,
    keep_time: jboolean,
) -> jobjectArray {
    operation(&mut env, &class, None, |env| {
        let label = optional_text(env, &label)?;
        let source = optional_text(env, &source)?;
        let destination = optional_text(env, &destination)?;
        Ok(move |files: &mut Files| {
            let options = Copy {
                move_file: move_file != 0,
                ignore_missing_source: ignore_missing_source != 0,
                allowed_types,
                overwrite: overwrite != 0,
                overwrite_same_type_only: overwrite_same_type_only != 0,
                keep_time: keep_time != 0,
            };
            files.copy_or_move(
                label.as_deref(),
                source.as_deref(),
                destination.as_deref(),
                &options,
            )
        })
    })
}

#[no_mangle]
pub extern "system" fn Java_com_termux_shared_jni_FilesJni_delete<'local>(
    mut env: JNIEnv<'local>,
    class: JClass<'local>,
    label: JString<'local>,
    path: JString<'local>,
    ignore_missing: jboolean,
    ignore_wrong_type: jboolean,
    allowed_types: jint,
) -> jobjectArray {
    operation(&mut env, &class, None, |env| {
        let label = optional_text(env, &label)?;
        let path = optional_text(env, &path)?;
        Ok(move |files: &mut Files| {
            files.delete(
                label.as_deref(),
                path.as_deref(),
                ignore_missing != 0,
                ignore_wrong_type != 0,
                allowed_types,
            )
        })
    })
}

#[no_mangle]
pub extern "system" fn Java_com_termux_shared_jni_FilesJni_clearDirectory<'local>(
    mut env: JNIEnv<'local>,
    class: JClass<'local>,
    label: JString<'local>,
    path: JString<'local>,
) -> jobjectArray {
    operation(&mut env, &class, None, |env| {
        let label = optional_text(env, &label)?;
        let path = optional_text(env, &path)?;
        Ok(move |files: &mut Files| files.clear_directory(label.as_deref(), path.as_deref()))
    })
}

#[no_mangle]
pub extern "system" fn Java_com_termux_shared_jni_FilesJni_deleteOldFiles<'local>(
    mut env: JNIEnv<'local>,
    class: JClass<'local>,
    label: JString<'local>,
    path: JString<'local>,
    directory_filter: JObject<'local>,
    days: jint,
    cutoff: jlong,
    ignore_missing: jboolean,
    allowed_types: jint,
) -> jobjectArray {
    operation(&mut env, &class, Some(&directory_filter), |env| {
        let label = optional_text(env, &label)?;
        let path = optional_text(env, &path)?;
        Ok(move |files: &mut Files| {
            files.delete_old_files(
                label.as_deref(),
                path.as_deref(),
                days,
                cutoff,
                ignore_missing != 0,
                allowed_types,
            )
        })
    })
}

#[no_mangle]
pub extern "system" fn Java_com_termux_shared_jni_FilesJni_checkFileToRead<'local>(
    mut env: JNIEnv<'local>,
    class: JClass<'local>,
    label: JString<'local>,
    path: JString<'local>,
    ignore_missing: jboolean,
) -> jobjectArray {
    operation(&mut env, &class, None, |env| {
        let label = optional_text(env, &label)?;
        let path = optional_text(env, &path)?;
        Ok(move |files: &mut Files| {
            files.check_file_to_read(
                &label.unwrap_or_default(),
                &path.unwrap_or_default(),
                ignore_missing != 0,
            )
        })
    })
}

#[no_mangle]
pub extern "system" fn Java_com_termux_shared_jni_FilesJni_prepareFileToWrite<'local>(
    mut env: JNIEnv<'local>,
    class: JClass<'local>,
    label: JString<'local>,
    path: JString<'local>,
) -> jobjectArray {
    operation(&mut env, &class, None, |env| {
        let label = optional_text(env, &label)?;
        let path = optional_text(env, &path)?;
        Ok(move |files: &mut Files| {
            files.prepare_file_to_write(&label.unwrap_or_default(), &path.unwrap_or_default())
        })
    })
}

#[no_mangle]
pub extern "system" fn Java_com_termux_shared_jni_FilesJni_setPermissions<'local>(
    mut env: JNIEnv<'local>,
    class: JClass<'local>,
    label: JString<'local>,
    path: JString<'local>,
    permissions: JString<'local>,
    missing_only: jboolean,
) -> jobjectArray {
    operation(&mut env, &class, None, |env| {
        let label = optional_text(env, &label)?;
        let path = optional_text(env, &path)?;
        let permissions = optional_text(env, &permissions)?;
        Ok(move |files: &mut Files| {
            // Java shows a missing text as "null", which is not valid either.
            let permissions = permissions.as_deref().unwrap_or("null");
            files.set_permissions(
                label.as_deref(),
                path.as_deref(),
                permissions,
                missing_only != 0,
            );
            Ok(())
        })
    })
}

#[no_mangle]
pub extern "system" fn Java_com_termux_shared_jni_FilesJni_checkPermissions<'local>(
    mut env: JNIEnv<'local>,
    class: JClass<'local>,
    label: JString<'local>,
    path: JString<'local>,
    permissions: JString<'local>,
    ignore_not_executable: jboolean,
) -> jobjectArray {
    operation(&mut env, &class, None, |env| {
        let label = optional_text(env, &label)?;
        let path = optional_text(env, &path)?;
        let permissions = optional_text(env, &permissions)?;
        Ok(move |files: &mut Files| {
            files.check_permissions(
                label.as_deref(),
                path.as_deref(),
                permissions.as_deref().unwrap_or("null"),
                ignore_not_executable != 0,
            )
        })
    })
}

#[no_mangle]
pub extern "system" fn Java_com_termux_shared_jni_FilesJni_writeText<'local>(
    mut env: JNIEnv<'local>,
    class: JClass<'local>,
    label: JString<'local>,
    path: JString<'local>,
    text: JString<'local>,
    append: jboolean,
) -> jobjectArray {
    operation(&mut env, &class, None, |env| {
        let label = text_argument(env, &label)?;
        let path = text_argument(env, &path)?;
        let text = text_argument(env, &text)?;
        Ok(move |files: &mut Files| files.write_text(&label, &path, &text, append != 0))
    })
}

/// Reads the stdout, stderr, exit code and error messages of a command.
fn read_result(env: &mut JNIEnv, texts: &JObjectArray, err: jint) -> Result<CommandResult, String> {
    let texts = crate::read_string_array(env, texts)?;
    let [stdout, stderr, exit_code, errmsg] =
        <[String; 4]>::try_from(texts).map_err(|_| "a result has four texts".to_owned())?;
    Ok(CommandResult {
        stdout,
        stderr,
        exit_code,
        errmsg,
        err,
    })
}

#[no_mangle]
pub extern "system" fn Java_com_termux_shared_jni_FilesJni_resultText<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    texts: JObjectArray<'local>,
    err: jint,
    failed: jboolean,
) -> jstring {
    guarded(&mut env, ptr::null_mut(), |env| {
        let text = read_result(env, &texts, err)?.text(failed != 0)?;
        new_string(env, &text)
    })
}

#[no_mangle]
pub extern "system" fn Java_com_termux_shared_jni_FilesJni_writeResultFile<'local>(
    mut env: JNIEnv<'local>,
    class: JClass<'local>,
    directory: JString<'local>,
    name: JString<'local>,
    text: JString<'local>,
    timestamp: JString<'local>,
    keep_time: jboolean,
) -> jobjectArray {
    operation(&mut env, &class, None, |env| {
        let directory = text_argument(env, &directory)?;
        let name = text_argument(env, &name)?;
        let text = text_argument(env, &text)?;
        let timestamp = text_argument(env, &timestamp)?;
        Ok(move |files: &mut Files| {
            results::write_file(files, &directory, &name, &text, &timestamp, keep_time != 0)
        })
    })
}

#[no_mangle]
pub extern "system" fn Java_com_termux_shared_jni_FilesJni_writeResultFiles<'local>(
    mut env: JNIEnv<'local>,
    class: JClass<'local>,
    directory: JString<'local>,
    suffix: JString<'local>,
    texts: JObjectArray<'local>,
    err: jint,
    timestamp: JString<'local>,
    keep_time: jboolean,
) -> jobjectArray {
    operation(&mut env, &class, None, |env| {
        let directory = text_argument(env, &directory)?;
        let suffix = text_argument(env, &suffix)?;
        let result = read_result(env, &texts, err)?;
        let timestamp = text_argument(env, &timestamp)?;
        Ok(move |files: &mut Files| {
            result.write_files(files, &directory, &suffix, &timestamp, keep_time != 0)
        })
    })
}

/// Returns null, the error of a directory as the other operations do, or only the class
/// and message of an exception.
#[no_mangle]
pub extern "system" fn Java_com_termux_shared_jni_FilesJni_extractBootstrap<'local>(
    mut env: JNIEnv<'local>,
    class: JClass<'local>,
    archive: JByteBuffer<'local>,
    directory: JString<'local>,
) -> jobjectArray {
    guarded(&mut env, ptr::null_mut(), |env| {
        let directory = text_argument(env, &directory)?;
        let text = |error: jni::errors::Error| error.to_string();
        let address = env.get_direct_buffer_address(&archive).map_err(text)?;
        let length = env.get_direct_buffer_capacity(&archive).map_err(text)?;
        // SAFETY: the buffer describes this memory. `archive` keeps it alive during the
        // call, and nothing writes to it.
        let archive = unsafe { std::slice::from_raw_parts(address, length) };
        let mut host = JavaHost {
            env,
            class: &class,
            directory_filter: None,
        };
        match bootstrap::extract(&mut Files::new(&mut host), archive, &directory) {
            Ok(()) => Ok(ptr::null_mut()),
            Err(Failure::Directory(error)) => error_to_java(env, &error).map_err(text),
            Err(Failure::Other(exception)) => {
                texts_to_java(env, vec![Some(exception.class), Some(&exception.message)])
                    .map_err(text)
            }
        }
    })
}
