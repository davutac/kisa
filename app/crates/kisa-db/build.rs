//! Compiles SQLite3 Multiple Ciphers, the SQLite that Kisa's database is written with, from its
//! author's repository, which is a submodule. SQLCipher and plain SQLite cannot read the database.
//!
//! `rusqlite` is told by its feature `in_gecko` that the app brings its own SQLite, and links none.

use std::env;
use std::path::Path;

const SOURCES: &str = "../../third_party/sqlite3mc/src";

/// What libsqlite3-sys sets for the SQLite it brings.
const BUNDLED: &[&str] = &[
    "-DSQLITE_CORE",
    "-DSQLITE_DEFAULT_FOREIGN_KEYS=1",
    "-DSQLITE_ENABLE_API_ARMOR",
    "-DSQLITE_ENABLE_COLUMN_METADATA",
    "-DSQLITE_ENABLE_DBSTAT_VTAB",
    "-DSQLITE_ENABLE_FTS3",
    "-DSQLITE_ENABLE_FTS3_PARENTHESIS",
    "-DSQLITE_ENABLE_FTS5",
    "-DSQLITE_ENABLE_JSON1",
    "-DSQLITE_ENABLE_LOAD_EXTENSION=1",
    "-DSQLITE_ENABLE_RTREE",
    "-DSQLITE_ENABLE_STAT4",
    "-DSQLITE_SOUNDEX",
    "-DSQLITE_THREADSAFE=1",
    "-DSQLITE_USE_URI",
    "-DHAVE_USLEEP=1",
    "-DHAVE_ISNAN",
    "-D_POSIX_THREAD_SAFE_FUNCTIONS", // for MinGW
];

/// Options as the Electron app's SQLite had them. All but the first change behaviour.
const AS_THE_ELECTRON_APP: &[&str] = &[
    // Counts no memory. Counting takes one lock for the whole process at every allocation, and
    // connections that work at the same time spent most of it waiting there.
    "-DSQLITE_DEFAULT_MEMSTATUS=0",
    "-DSQLITE_DQS=0",
    "-DSQLITE_LIKE_DOESNT_MATCH_BLOBS",
    "-DSQLITE_DEFAULT_WAL_SYNCHRONOUS=1",
    "-DSQLITE_ENABLE_MATH_FUNCTIONS",
    "-DSQLITE_ENABLE_UPDATE_DELETE_LIMIT",
];

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed={SOURCES}");

    let source = Path::new(SOURCES).join("sqlite3mc.c");
    assert!(
        source.exists(),
        "SQLite is not here yet. Fetch it with: git submodule update --init"
    );

    let mut build = cc::Build::new();
    build.file(source).warnings(false);

    for folder in ["", "aegis/include", "argon2/include"] {
        build.include(Path::new(SOURCES).join(folder));
    }

    for flag in BUNDLED.iter().chain(AS_THE_ELECTRON_APP) {
        build.flag(flag);
    }

    if env::var_os("CARGO_CFG_WINDOWS").is_none() {
        build.flag("-DHAVE_LOCALTIME_R");
    }

    // Otherwise a debug build has a debug SQLite: `cc` takes the level of this crate. Every open
    // derives a key in 64007 rounds, which then took half a second, and the tests open hundreds.
    if env::var("OPT_LEVEL").as_deref() == Ok("0") {
        build.opt_level(2);
    }

    // The whole library, since what calls it is linked after it.
    build.link_lib_modifier("+whole-archive");
    build.compile("sqlite3mc");
}
