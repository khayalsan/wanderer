//! Handle-relative creation of checked Windows transfer entries and private journals.
use std::{
    ffi::OsStr,
    fs::File,
    io,
    mem::size_of,
    os::windows::{
        fs::MetadataExt,
        io::{AsRawHandle, FromRawHandle},
    },
    ptr::{null, null_mut},
};
use windows_sys::Win32::{
    Foundation::{CloseHandle, HANDLE},
    Storage::FileSystem::{
        FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_NORMAL, FILE_ATTRIBUTE_REPARSE_POINT,
        FILE_GENERIC_WRITE, FILE_LIST_DIRECTORY, FILE_READ_ATTRIBUTES, FILE_READ_DATA,
        FILE_SHARE_READ, FILE_TRAVERSE,
    },
};

const SYNCHRONIZE: u32 = 0x0010_0000;
const OBJ_CASE_INSENSITIVE: u32 = 0x40;
const OBJ_DONT_REPARSE: u32 = 0x1000;
const FILE_OPEN: u32 = 1;
const FILE_CREATE: u32 = 2;
const FILE_OPENED: usize = 1;
const FILE_CREATED: usize = 2;
const FILE_DIRECTORY_FILE: u32 = 1;
const FILE_WRITE_THROUGH: u32 = 2;
const FILE_NON_DIRECTORY_FILE: u32 = 0x40;
const FILE_SYNCHRONOUS_IO_NONALERT: u32 = 0x20;
const FILE_OPEN_REPARSE_POINT: u32 = 0x0020_0000;

#[repr(C)]
struct UnicodeString {
    length: u16,
    max_length: u16,
    buffer: *mut u16,
}
#[repr(C)]
struct ObjectAttributes {
    length: u32,
    root: HANDLE,
    name: *mut UnicodeString,
    attributes: u32,
    security: *mut core::ffi::c_void,
    qos: *mut core::ffi::c_void,
}
#[repr(C)]
struct IoStatus {
    status_or_pointer: isize,
    information: usize,
}

#[link(name = "ntdll")]
unsafe extern "system" {
    fn NtCreateFile(
        handle: *mut HANDLE,
        access: u32,
        attributes: *mut ObjectAttributes,
        io_status: *mut IoStatus,
        allocation_size: *const i64,
        file_attributes: u32,
        share: u32,
        disposition: u32,
        create_options: u32,
        ea_buffer: *const core::ffi::c_void,
        ea_length: u32,
    ) -> i32;
    fn RtlNtStatusToDosError(status: i32) -> u32;
}

pub(super) fn plain_name(name: &OsStr) -> Result<&str, String> {
    let name = name.to_str().ok_or("Dropped item name is unavailable")?;
    let stem = name
        .split('.')
        .next()
        .unwrap_or("")
        .trim_end_matches(' ')
        .to_ascii_uppercase();
    let reserved = matches!(
        stem.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$" | "CLOCK$"
    ) || stem
        .strip_prefix("COM")
        .or_else(|| stem.strip_prefix("LPT"))
        .is_some_and(|suffix| {
            matches!(
                suffix,
                "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
            )
        });
    if name.is_empty()
        || name.ends_with('.')
        || name.ends_with(' ')
        || reserved
        || name
            .chars()
            .any(|ch| ch.is_control() || r#"\/:*?"<>|"#.contains(ch))
        || name.encode_utf16().count() > 255
    {
        return Err("Dropped item has an unsupported Windows name".into());
    }
    Ok(name)
}

pub(super) fn open_child(
    parent: &File,
    name: &str,
    directory: Option<bool>,
    create: bool,
) -> Result<File, String> {
    let options = FILE_OPEN_REPARSE_POINT
        | FILE_SYNCHRONOUS_IO_NONALERT
        | match directory {
            Some(true) => FILE_DIRECTORY_FILE,
            Some(false) => FILE_NON_DIRECTORY_FILE,
            None => 0,
        };
    let (access, share, disposition, attributes, expected) = if create {
        if directory == Some(true) {
            (
                FILE_TRAVERSE | FILE_READ_ATTRIBUTES,
                FILE_SHARE_READ,
                FILE_CREATE,
                FILE_ATTRIBUTE_DIRECTORY,
                FILE_CREATED,
            )
        } else {
            (
                FILE_GENERIC_WRITE | FILE_READ_ATTRIBUTES,
                0,
                FILE_CREATE,
                FILE_ATTRIBUTE_NORMAL,
                FILE_CREATED,
            )
        }
    } else {
        let access = if directory == Some(true) {
            FILE_LIST_DIRECTORY | FILE_TRAVERSE
        } else {
            FILE_READ_DATA
        };
        (
            access | FILE_READ_ATTRIBUTES,
            FILE_SHARE_READ,
            FILE_OPEN,
            0,
            FILE_OPENED,
        )
    };
    open_child_with(
        parent,
        name,
        directory,
        create,
        options,
        access,
        share,
        disposition,
        attributes,
        expected,
        null_mut(),
    )
}

/// The batch caller holds a checked local directory. FILE_CREATE returns the
/// exact new object; there is no path reopen or "open existing" fallback.
pub(crate) fn create_batch_child(
    parent: &File,
    name: &str,
    directory: bool,
) -> Result<File, String> {
    let access = FILE_READ_ATTRIBUTES
        | if directory {
            FILE_TRAVERSE
        } else {
            FILE_GENERIC_WRITE | windows_sys::Win32::Storage::FileSystem::FILE_READ_DATA
        };
    let share = if directory {
        FILE_SHARE_READ | windows_sys::Win32::Storage::FileSystem::FILE_SHARE_WRITE
    } else {
        0
    };
    let options = FILE_OPEN_REPARSE_POINT
        | FILE_SYNCHRONOUS_IO_NONALERT
        | if directory {
            FILE_DIRECTORY_FILE
        } else {
            FILE_NON_DIRECTORY_FILE | FILE_WRITE_THROUGH
        };
    open_child_with(
        parent,
        name,
        Some(directory),
        true,
        options,
        access,
        share,
        FILE_CREATE,
        if directory {
            FILE_ATTRIBUTE_DIRECTORY
        } else {
            FILE_ATTRIBUTE_NORMAL
        },
        FILE_CREATED,
        null_mut(),
    )
}

/// Create a fresh owner-private directory or journal. Protect the DACL at
/// creation time, before the object can contain staged or recovery data.
pub(crate) fn create_private_batch_child(
    parent: &File,
    name: &str,
    directory: bool,
) -> Result<File, String> {
    use windows_sys::Win32::{
        Foundation::LocalFree,
        Security::Authorization::ConvertStringSecurityDescriptorToSecurityDescriptorW,
    };
    let sddl = if directory {
        "D:P(A;OICI;FA;;;OW)(A;OICI;FA;;;SY)"
    } else {
        "D:P(A;;FA;;;OW)(A;;FA;;;SY)"
    };
    let sddl: Vec<u16> = sddl.encode_utf16().chain([0]).collect();
    let mut descriptor = null_mut();
    if unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            sddl.as_ptr(),
            1,
            &mut descriptor,
            null_mut(),
        )
    } == 0
    {
        return Err("Could not prepare a private Move location".into());
    }
    let options = FILE_OPEN_REPARSE_POINT
        | FILE_SYNCHRONOUS_IO_NONALERT
        | if directory {
            FILE_DIRECTORY_FILE
        } else {
            FILE_NON_DIRECTORY_FILE | FILE_WRITE_THROUGH
        };
    let access = FILE_READ_ATTRIBUTES
        | if directory {
            FILE_TRAVERSE
        } else {
            FILE_GENERIC_WRITE
        };
    let share = if directory {
        FILE_SHARE_READ | windows_sys::Win32::Storage::FileSystem::FILE_SHARE_WRITE
    } else {
        0
    };
    let result = open_child_with(
        parent,
        name,
        Some(directory),
        true,
        options,
        access,
        share,
        FILE_CREATE,
        if directory {
            FILE_ATTRIBUTE_DIRECTORY
        } else {
            FILE_ATTRIBUTE_NORMAL
        },
        FILE_CREATED,
        descriptor,
    );
    unsafe {
        LocalFree(descriptor);
    }
    result
}

// Metadata-only directory traversal may take longer than a drop review.
// Allow rename/delete; the caller binds children to this handle and checks
// location again before including their totals.
pub(super) fn open_folder_for_size(parent: &File, name: &str) -> Result<File, String> {
    use windows_sys::Win32::Storage::FileSystem::{FILE_SHARE_DELETE, FILE_SHARE_WRITE};
    let access = FILE_LIST_DIRECTORY | FILE_TRAVERSE | FILE_READ_ATTRIBUTES;
    let share = FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE;
    let options = FILE_DIRECTORY_FILE | FILE_OPEN_REPARSE_POINT | FILE_SYNCHRONOUS_IO_NONALERT;
    open_child_with(
        parent,
        name,
        Some(true),
        false,
        options,
        access,
        share,
        FILE_OPEN,
        0,
        FILE_OPENED,
        null_mut(),
    )
}

fn open_child_with(
    parent: &File,
    name: &str,
    directory: Option<bool>,
    create: bool,
    options: u32,
    access: u32,
    share: u32,
    disposition: u32,
    attributes: u32,
    expected: usize,
    security: *mut core::ffi::c_void,
) -> Result<File, String> {
    let mut wide: Vec<u16> = plain_name(OsStr::new(name))?.encode_utf16().collect();
    let bytes = (wide.len() * size_of::<u16>()) as u16;
    let mut unicode = UnicodeString {
        length: bytes,
        max_length: bytes,
        buffer: wide.as_mut_ptr(),
    };
    let mut object = ObjectAttributes {
        length: size_of::<ObjectAttributes>() as u32,
        root: parent.as_raw_handle(),
        name: &mut unicode,
        attributes: OBJ_CASE_INSENSITIVE | OBJ_DONT_REPARSE,
        security,
        qos: null_mut(),
    };
    let mut io_status = IoStatus {
        status_or_pointer: 0,
        information: 0,
    };
    let mut handle = null_mut();
    let status = unsafe {
        NtCreateFile(
            &mut handle,
            SYNCHRONIZE | access,
            &mut object,
            &mut io_status,
            null(),
            attributes,
            share,
            disposition,
            options,
            null(),
            0,
        )
    };
    if status < 0 || handle.is_null() || handle as isize == -1 || io_status.information != expected
    {
        if !handle.is_null() && handle as isize != -1 {
            unsafe {
                CloseHandle(handle);
            }
        }
        let error = io::Error::from_raw_os_error(unsafe { RtlNtStatusToDosError(status) } as i32);
        if create && error.kind() == io::ErrorKind::AlreadyExists {
            return Err("An item with that name already exists. It was not replaced.".into());
        }
        return Err(format!(
            "Could not {} {name}: {error}",
            if create { "create" } else { "read" }
        ));
    }
    let file = unsafe { File::from_raw_handle(handle) };
    let metadata = file
        .metadata()
        .map_err(|_| format!("Cannot inspect {name}"))?;
    if metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
        || directory.is_some_and(|expected| expected != metadata.is_dir())
        || (!metadata.is_file() && !metadata.is_dir())
    {
        return Err(format!("Links and junctions are not supported: {name}"));
    }
    Ok(file)
}
