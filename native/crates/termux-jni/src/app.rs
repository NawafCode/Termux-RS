//! JNI bindings of `com.termux.shared.jni.AppJni`.

use std::ptr;

use jni::objects::{JClass, JObject, JString, JValue};
use jni::sys::{jboolean, jint, jobjectArray, jstring};
use jni::JNIEnv;

use termux_app::documents::{self, Document};
use termux_app::{identity, service_logic, system_properties, termux_paths};

use crate::text_utils::{guarded, new_string, new_string_array, text_argument};

#[no_mangle]
pub extern "system" fn Java_com_termux_shared_jni_AppJni_notificationText<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    sessions: jint,
    tasks: jint,
    wake_lock_held: jboolean,
) -> jstring {
    guarded(&mut env, ptr::null_mut(), |env| {
        let text =
            service_logic::notification_text(sessions.into(), tasks.into(), wake_lock_held != 0)?;
        new_string(env, &text)
    })
}

#[no_mangle]
pub extern "system" fn Java_com_termux_shared_jni_AppJni_sessionAction<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    action: jint,
    sessions: jint,
) -> jint {
    guarded(&mut env, 0, |_| {
        Ok(service_logic::session_action(action.into(), sessions.into())? as jint)
    })
}

#[no_mangle]
pub extern "system" fn Java_com_termux_shared_jni_AppJni_shellCreateMode<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    mode: JString<'local>,
    name: JString<'local>,
) -> jint {
    guarded(&mut env, 0, |env| {
        let mode = text_argument(env, &mode)?;
        let name = text_argument(env, &name)?;
        Ok(service_logic::shell_create_mode(mode, name)? as jint)
    })
}

/// Returns six texts for each document, which `DocumentInfo` in Java reads.
fn documents_to_java(env: &mut JNIEnv, documents: Vec<Document>) -> Result<jobjectArray, String> {
    let mut texts = Vec::with_capacity(documents.len() * 6);
    for document in documents {
        texts.extend([
            document.id,
            document.name,
            document.is_directory.to_string(),
            document.size.to_string(),
            document.modified.to_string(),
            document.flags.to_string(),
        ]);
    }
    new_string_array(env, &texts)
}

#[no_mangle]
pub extern "system" fn Java_com_termux_shared_jni_AppJni_document<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    id: JString<'local>,
) -> jobjectArray {
    guarded(&mut env, ptr::null_mut(), |env| {
        let id = text_argument(env, &id)?;
        documents_to_java(env, vec![Document::new(&id)])
    })
}

/// Returns null if the directory cannot be read.
#[no_mangle]
pub extern "system" fn Java_com_termux_shared_jni_AppJni_childDocuments<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    directory: JString<'local>,
) -> jobjectArray {
    guarded(&mut env, ptr::null_mut(), |env| {
        let directory = text_argument(env, &directory)?;
        match documents::children(&directory) {
            Some(children) => documents_to_java(env, children),
            None => Ok(ptr::null_mut()),
        }
    })
}

/// Returns null if a directory cannot be read.
#[no_mangle]
pub extern "system" fn Java_com_termux_shared_jni_AppJni_searchDocuments<'local>(
    mut env: JNIEnv<'local>,
    class: JClass<'local>,
    root: JString<'local>,
    query: JString<'local>,
    home: JString<'local>,
    has_own_letter_case: jboolean,
) -> jobjectArray {
    guarded(&mut env, ptr::null_mut(), |env| {
        let root = text_argument(env, &root)?;
        let query = text_argument(env, &query)?;
        let home = text_argument(env, &home)?;
        let found = documents::search(&root, &query, &home, |name| {
            if name.is_ascii() && has_own_letter_case == 0 {
                return Some(name.to_ascii_lowercase());
            }
            // An exception stays pending, so that the caller in Java gets it.
            java_lowercase(env, &class, &name).ok()
        });
        match found {
            Some(found) => documents_to_java(env, found),
            None => Ok(ptr::null_mut()),
        }
    })
}

fn java_lowercase(env: &mut JNIEnv, class: &JClass, name: &str) -> Result<String, String> {
    let text = |error: jni::errors::Error| error.to_string();
    let name = env.new_string(name).map_err(text)?;
    let result = env
        .call_static_method(
            class,
            "toLowerCase",
            "(Ljava/lang/String;)Ljava/lang/String;",
            &[JValue::Object(&name)],
        )
        .and_then(|value| value.l())
        .map_err(text)?;
    let result = JString::from(result);
    let lowercase = text_argument(env, &result)?;
    // A search can pass many names.
    let _ = env.delete_local_ref(name);
    let _ = env.delete_local_ref(result);
    Ok(lowercase)
}

/// Stores the path in the first element of `path`, also if it could not be created.
#[no_mangle]
pub extern "system" fn Java_com_termux_shared_jni_AppJni_createDocument<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    parent: JString<'local>,
    name: JString<'local>,
    is_directory: jboolean,
    path: JObject<'local>,
) -> jboolean {
    guarded(&mut env, 0, |env| {
        let parent = text_argument(env, &parent)?;
        let name = text_argument(env, &name)?;
        let (created_path, created) = documents::create(&parent, &name, is_directory != 0);
        let text = env
            .new_string(created_path)
            .map_err(|error| error.to_string())?;
        env.set_object_array_element(jni::objects::JObjectArray::from(path), 0, text)
            .map_err(|error| error.to_string())?;
        Ok(created.into())
    })
}

#[no_mangle]
pub extern "system" fn Java_com_termux_shared_jni_AppJni_systemProperties<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    output: JString<'local>,
) -> jobjectArray {
    guarded(&mut env, ptr::null_mut(), |env| {
        let properties = system_properties::parse(text_argument(env, &output)?)?;
        new_string_array(env, &properties)
    })
}

fn optional_string(env: &mut JNIEnv, text: Option<String>) -> Result<jstring, String> {
    text.map_or(Ok(ptr::null_mut()), |text| new_string(env, &text))
}

/// Returns null for a user without a name.
#[no_mangle]
pub extern "system" fn Java_com_termux_shared_jni_AppJni_userName<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    uid: jint,
) -> jstring {
    guarded(&mut env, ptr::null_mut(), |env| {
        let name = u32::try_from(uid).ok().and_then(identity::user_name);
        optional_string(env, name)
    })
}

/// Returns null if the context cannot be read. A `pid` of 0 is this process.
#[no_mangle]
pub extern "system" fn Java_com_termux_shared_jni_AppJni_processContext<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    pid: jint,
) -> jstring {
    guarded(&mut env, ptr::null_mut(), |env| {
        optional_string(env, identity::process_context((pid != 0).then_some(pid)))
    })
}

/// Returns null if the context cannot be read.
#[no_mangle]
pub extern "system" fn Java_com_termux_shared_jni_AppJni_fileContext<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    path: JString<'local>,
) -> jstring {
    guarded(&mut env, ptr::null_mut(), |env| {
        let path = text_argument(env, &path)?;
        optional_string(env, identity::file_context(&path))
    })
}

#[no_mangle]
pub extern "system" fn Java_com_termux_shared_jni_AppJni_expandPath<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    path: JString<'local>,
    prefix: JString<'local>,
    home: JString<'local>,
) -> jstring {
    guarded(&mut env, ptr::null_mut(), |env| {
        let path = text_argument(env, &path)?;
        let prefix = text_argument(env, &prefix)?;
        let home = text_argument(env, &home)?;
        new_string(env, &termux_paths::expand(&path, &prefix, &home))
    })
}

#[no_mangle]
pub extern "system" fn Java_com_termux_shared_jni_AppJni_unexpandPath<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    path: JString<'local>,
    prefix: JString<'local>,
    home: JString<'local>,
) -> jstring {
    guarded(&mut env, ptr::null_mut(), |env| {
        let path = text_argument(env, &path)?;
        let prefix = text_argument(env, &prefix)?;
        let home = text_argument(env, &home)?;
        new_string(env, &termux_paths::unexpand(&path, &prefix, &home))
    })
}

#[no_mangle]
pub extern "system" fn Java_com_termux_shared_jni_AppJni_workingDirectoryParent<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    path: JString<'local>,
    files: JString<'local>,
    storage: JString<'local>,
    external_storage: JString<'local>,
) -> jstring {
    guarded(&mut env, ptr::null_mut(), |env| {
        let path = text_argument(env, &path)?;
        let files = text_argument(env, &files)?;
        let storage = text_argument(env, &storage)?;
        let external = text_argument(env, &external_storage)?;
        let parent = termux_paths::working_directory_parent(&path, &files, &storage, &external);
        new_string(env, parent)
    })
}
