//! The store's calls: what to ask, and what its replies say.
//!
//! Each call is a POST of a protobuf message to [`API`] plus the call's name, and each reply is a
//! protobuf message holding whether it worked, what the store said, and the items asked for. The
//! field numbers are the schema's (`ApiProtos.proto`, in the store's client libraries); the store
//! skips fields it does not know, and so does this.

use crate::wire::{Garbled, Reader, Value, Writer};
use std::fmt;

/// Where the store answers.
pub const API: &str = "https://retrostore.org/api/";

/// How many titles to ask for at once. The store lists every title it holds, for every machine,
/// a page at a time; this is a page far bigger than the whole store, so one is all of it.
const PAGE: u64 = 1000;

/// The schema's number for the Model I, which is the only machine this emulates.
const MODEL_I: u64 = 1;

/// The picture server the store keeps its screenshots on.
const PICTURES: &str = "https://lh3.googleusercontent.com/";

/// How a thumbnail is asked for: 160 pixels on its longer side (`s160`), as a PNG (`-rp`)
/// whatever the screenshot was uploaded as, so that one decoder reads every one of them.
const THUMBNAIL: &str = "=s160-rp";

/// A request to make.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Request {
    pub url: String,
    /// What to POST, or `None` for a plain GET.
    pub body: Option<Vec<u8>>,
}

impl Request {
    /// Every title in the store.
    pub fn catalogue() -> Request {
        // `ListAppsParams`: `num` is field 2. `start` is 0, protobuf's default, so it is left out.
        Request::call("listApps", Writer::default().varint(2, PAGE).finish())
    }

    /// What files a title comes as and how big each is, without the files.
    pub fn refs(id: &str) -> Request {
        // `FetchMediaImageRefsParams`: `app_id` is field 1.
        Request::call(
            "fetchMediaImageRefs",
            Writer::default().bytes(1, id.as_bytes()).finish(),
        )
    }

    /// A title's files of one kind.
    pub fn files(id: &str, kind: Kind) -> Request {
        // `FetchMediaImagesParams`: `app_id` is field 1, and field 2 narrows it to the kinds
        // listed, so a title that also comes as a 256 KB disk does not send the disk along.
        Request::call(
            "fetchMediaImages",
            Writer::default()
                .bytes(1, id.as_bytes())
                .varint(2, kind.code())
                .finish(),
        )
    }

    fn call(name: &str, body: Vec<u8>) -> Request {
        Request {
            url: format!("{API}{name}"),
            body: Some(body),
        }
    }
}

/// What a file is: the schema's `MediaType`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Disk,
    Cassette,
    /// A `/CMD` program.
    Command,
    Basic,
}

impl Kind {
    fn code(self) -> u64 {
        match self {
            Kind::Disk => 1,
            Kind::Cassette => 2,
            Kind::Command => 3,
            Kind::Basic => 4,
        }
    }

    fn of(code: u64) -> Option<Kind> {
        Some(match code {
            1 => Kind::Disk,
            2 => Kind::Cassette,
            3 => Kind::Command,
            4 => Kind::Basic,
            _ => return None,
        })
    }
}

/// One title in the store.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Title {
    pub id: String,
    pub name: String,
    pub version: String,
    pub description: String,
    /// Who wrote it, which is not always who put it in the store.
    pub author: String,
    /// The year it came out, when the store knows it.
    pub year: Option<u16>,
    /// The store's screenshots, as it gave them. [`Title::thumbnail`] is what to fetch.
    pub screenshots: Vec<String>,
}

impl Title {
    /// "author, year, size", with whatever the store left out left out: the line under a title's
    /// name on every front end. `size` is already said, as the front end says sizes.
    pub fn about(&self, size: Option<&str>) -> String {
        let year = self.year.map(|y| y.to_string());
        [Some(self.author.as_str()), year.as_deref(), size]
            .into_iter()
            .flatten()
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()
            .join(", ")
    }

    /// Where to fetch a small picture of this title from, if it has one that can be trusted.
    ///
    /// The URL comes from the store, and a front end may hand it to another program to fetch.
    /// So it is taken only from the picture server the store uses, and only when the picture's
    /// name is letters, digits, `_` and `-`, which every one of the store's is: nothing that
    /// could be read as an option, a quote or a second command gets through. It asks for 160
    /// pixels on the longer side, as a PNG whatever the screenshot was uploaded as.
    pub fn thumbnail(&self) -> Option<String> {
        self.screenshots.iter().find_map(|url| thumbnail(url))
    }
}

fn thumbnail(url: &str) -> Option<String> {
    let rest = url.strip_prefix(PICTURES)?;
    let (name, options) = match rest.split_once('=') {
        Some((name, options)) => (name, Some(options)),
        None => (rest, None),
    };
    let plain = |s: &str, also: &[u8]| {
        !s.is_empty()
            && s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || also.contains(&b))
    };
    if !plain(name, b"_-") || options.is_some_and(|o| !plain(o, b"-")) {
        return None;
    }
    Some(format!("{PICTURES}{name}{THUMBNAIL}"))
}

/// A file a title comes as, described but not fetched.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct FileRef {
    pub kind: Kind,
    /// What the store calls it, which is often only `command.CMD` or `disk_0.dsk`.
    pub name: String,
    pub size: u32,
}

/// A file a title comes as.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct File {
    pub kind: Kind,
    pub name: String,
    pub data: Vec<u8>,
}

/// Why a reply did not give what was asked for.
///
/// Its `Display` is written by hand, on purpose: nothing sits behind either variant for a
/// `source()` to return, and this crate takes no dependency it can do without.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum StoreError {
    /// The store answered, and said no, with its own reason.
    Refused(String),
    /// What came back was not the message it should have been.
    Garbled(&'static str),
}

impl fmt::Display for StoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            StoreError::Refused(why) if why.is_empty() => write!(f, "the store said no"),
            StoreError::Refused(why) => write!(f, "the store said no: {why}"),
            StoreError::Garbled(what) => write!(f, "the store's reply could not be read: {what}"),
        }
    }
}

impl std::error::Error for StoreError {}

impl From<Garbled> for StoreError {
    fn from(g: Garbled) -> StoreError {
        StoreError::Garbled(g.0)
    }
}

/// The Model I titles in a reply to [`Request::catalogue`], in the store's order, which is by name.
pub fn catalogue(reply: &[u8]) -> Result<Vec<Title>, StoreError> {
    let mut titles = Vec::new();
    for item in items(reply)? {
        if let Some(title) = title(item)? {
            titles.push(title);
        }
    }
    Ok(titles)
}

/// The files described in a reply to [`Request::refs`].
pub fn refs(reply: &[u8]) -> Result<Vec<FileRef>, StoreError> {
    let mut out = Vec::new();
    for item in items(reply)? {
        // `MediaImageRef`: type 1, filename 2, size 6.
        let (mut kind, mut name, mut size) = (None, String::new(), 0);
        let mut fields = Reader::new(item);
        while let Some(field) = fields.field()? {
            match field {
                (1, Value::Varint(code)) => kind = Kind::of(code),
                (2, Value::Bytes(b)) => name = text(b),
                (6, Value::Varint(n)) => size = u32::try_from(n).unwrap_or(0),
                _ => {}
            }
        }
        // The store leaves empty files out of this reply itself; an entry of a kind the schema
        // has added since is passed over.
        if let (Some(kind), true) = (kind, size > 0) {
            out.push(FileRef { kind, name, size });
        }
    }
    Ok(out)
}

/// The files in a reply to [`Request::files`].
pub fn files(reply: &[u8]) -> Result<Vec<File>, StoreError> {
    let mut out = Vec::new();
    for item in items(reply)? {
        // `MediaImage`: type 1, filename 2, data 3.
        let (mut kind, mut name, mut data) = (None, String::new(), Vec::new());
        let mut fields = Reader::new(item);
        while let Some(field) = fields.field()? {
            match field {
                (1, Value::Varint(code)) => kind = Kind::of(code),
                (2, Value::Bytes(b)) => name = text(b),
                (3, Value::Bytes(b)) => data = b.to_vec(),
                _ => {}
            }
        }
        // This reply comes in fixed slots, four disks and then one of each other kind asked for,
        // and the slots a title has nothing for are sent empty.
        if let (Some(kind), false) = (kind, data.is_empty()) {
            out.push(File { kind, name, data });
        }
    }
    Ok(out)
}

/// The items in a reply, once it is known to have worked.
///
/// Every reply is `success` 1, `message` 2 and the items 3. A failure leaves `success` out
/// altogether, because false is protobuf's default and defaults are not written; so a missing
/// `success` means it did not work, which is also the safe way to read it.
fn items(reply: &[u8]) -> Result<Vec<&[u8]>, StoreError> {
    let (mut worked, mut message, mut items) = (false, String::new(), Vec::new());
    let mut fields = Reader::new(reply);
    while let Some(field) = fields.field()? {
        match field {
            (1, Value::Varint(b)) => worked = b != 0,
            (2, Value::Bytes(b)) => message = text(b),
            (3, Value::Bytes(item)) => items.push(item),
            _ => {}
        }
    }
    if worked {
        Ok(items)
    } else {
        Err(StoreError::Refused(message))
    }
}

/// One `App`, or `None` when it is for another machine.
fn title(item: &[u8]) -> Result<Option<Title>, Garbled> {
    let mut title = Title::default();
    let mut model = 0;
    let mut fields = Reader::new(item);
    while let Some(field) = fields.field()? {
        match field {
            (1, Value::Bytes(b)) => title.id = text(b),
            (2, Value::Bytes(b)) => title.name = text(b),
            (3, Value::Bytes(b)) => title.version = text(b),
            (4, Value::Bytes(b)) => title.description = text(b),
            // An int32, so a negative year arrives as a ten-byte number and is dropped here.
            (5, Value::Varint(y)) => title.year = u16::try_from(y).ok().filter(|&y| y != 0),
            (6, Value::Bytes(b)) => title.screenshots.push(text(b)),
            (7, Value::Bytes(b)) => title.author = text(b),
            (8, Value::Bytes(ext)) => {
                // `Trs80Extension`: the model is field 1.
                let mut ext = Reader::new(ext);
                while let Some(field) = ext.field()? {
                    if let (1, Value::Varint(m)) = field {
                        model = m;
                    }
                }
            }
            _ => {}
        }
    }
    // A title the store cannot name cannot be fetched, so it is not listed either.
    Ok((model == MODEL_I && !title.id.is_empty()).then_some(title))
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The tab's words are this crate's, which the window calls and the phones are sent: each
    /// front end wrote them out, and the window said ", 1981" for a title with no author.
    #[test]
    fn the_tab_counts_its_titles_and_says_what_each_is() {
        assert_eq!(
            crate::titles_line(1),
            "1 title for the Model I, from retrostore.org"
        );
        assert_eq!(
            crate::titles_line(12),
            "12 titles for the Model I, from retrostore.org"
        );
        assert!(crate::ASKING.starts_with("Asking retrostore.org"));
        let title = Title {
            author: "Jo".into(),
            year: Some(1981),
            ..Title::default()
        };
        assert_eq!(title.about(Some("3 KB")), "Jo, 1981, 3 KB");
        let anonymous = Title {
            year: Some(1981),
            ..Title::default()
        };
        assert_eq!(anonymous.about(None), "1981");
        assert_eq!(Title::default().about(None), "");
    }

    /// An `App`, as the store writes one.
    fn app(id: &str, name: &str, model: u64) -> Vec<u8> {
        Writer::default()
            .bytes(1, id.as_bytes())
            .bytes(2, name.as_bytes())
            .bytes(3, b"1.0")
            .bytes(4, b"A game.")
            .varint(5, 1981)
            .bytes(6, b"https://lh3.googleusercontent.com/abc-_9=s800")
            .bytes(6, b"https://lh3.googleusercontent.com/second=s800")
            .bytes(7, b"Someone")
            .bytes(8, &Writer::default().varint(1, model).finish())
            .finish()
    }

    fn worked(items: &[Vec<u8>]) -> Vec<u8> {
        let mut reply = Writer::default().varint(1, 1).bytes(2, b"All good :-)");
        for item in items {
            reply = reply.bytes(3, item);
        }
        reply.finish()
    }

    /// The requests are the schema's messages, byte for byte.
    #[test]
    fn requests_are_the_schemas_messages() {
        let list = Request::catalogue();
        assert_eq!(list.url, "https://retrostore.org/api/listApps");
        // num (field 2) = 1000; start is 0 and so not written.
        assert_eq!(list.body, Some(vec![0x10, 0xE8, 0x07]));

        let refs = Request::refs("ab");
        assert_eq!(refs.url, "https://retrostore.org/api/fetchMediaImageRefs");
        assert_eq!(refs.body, Some(vec![0x0A, 0x02, b'a', b'b']));

        let files = Request::files("ab", Kind::Command);
        assert_eq!(files.url, "https://retrostore.org/api/fetchMediaImages");
        assert_eq!(files.body, Some(vec![0x0A, 0x02, b'a', b'b', 0x10, 0x03]));
    }

    #[test]
    fn the_catalogue_holds_the_model_i_titles_only() {
        let reply = worked(&[app("1", "Model I game", 1), app("3", "Model III game", 2)]);
        let titles = catalogue(&reply).unwrap();
        assert_eq!(titles.len(), 1);
        let t = &titles[0];
        assert_eq!((t.id.as_str(), t.name.as_str()), ("1", "Model I game"));
        assert_eq!((t.version.as_str(), t.author.as_str()), ("1.0", "Someone"));
        assert_eq!(t.description, "A game.");
        assert_eq!(t.year, Some(1981));
        assert_eq!(t.screenshots.len(), 2);
    }

    /// A title with no model, or the store's `UNKNOWN_MODEL`, is not one for this machine.
    #[test]
    fn a_title_of_no_known_model_is_left_out() {
        let none = Writer::default()
            .bytes(1, b"x")
            .bytes(2, b"No model")
            .finish();
        let unknown = app("y", "Unknown", 0);
        assert_eq!(catalogue(&worked(&[none, unknown])).unwrap(), vec![]);
    }

    /// Fields the schema does not have yet are passed over, wherever they are.
    #[test]
    fn fields_added_later_are_skipped() {
        let mut item = app("1", "Game", 1);
        item.extend(
            Writer::default()
                .varint(9, 5)
                .bytes(10, b"new")
                .fixed32(11, 1)
                .finish(),
        );
        let mut reply = worked(&[item]);
        reply.extend(
            Writer::default()
                .varint(7, 1)
                .bytes(8, b"also new")
                .finish(),
        );
        assert_eq!(catalogue(&reply).unwrap().len(), 1);
    }

    #[test]
    fn a_year_the_store_does_not_know_is_none() {
        let zero = Writer::default()
            .bytes(1, b"1")
            .varint(5, 0)
            .bytes(8, &Writer::default().varint(1, 1).finish())
            .finish();
        // -1 as an int32, which the wire carries as ten bytes of ones.
        let negative = Writer::default()
            .bytes(1, b"2")
            .varint(5, u64::MAX)
            .bytes(8, &Writer::default().varint(1, 1).finish())
            .finish();
        let titles = catalogue(&worked(&[zero, negative])).unwrap();
        assert_eq!(
            titles.iter().map(|t| t.year).collect::<Vec<_>>(),
            [None, None]
        );
    }

    /// The store's own failure replies leave `success` out entirely, as these two do.
    #[test]
    fn a_refusal_carries_the_stores_reason() {
        let reply = Writer::default()
            .bytes(2, b"Cannot find app with ID 'x'.")
            .finish();
        let err = refs(&reply).unwrap_err();
        assert_eq!(
            err,
            StoreError::Refused("Cannot find app with ID 'x'.".into())
        );
        assert_eq!(
            err.to_string(),
            "the store said no: Cannot find app with ID 'x'."
        );
        assert_eq!(catalogue(&[]), Err(StoreError::Refused(String::new())));
    }

    /// What the store sends when it fails before it can answer, which is HTML, is refused.
    #[test]
    fn an_error_page_is_not_a_reply() {
        let page = b"<html><head><title>Error 500</title></head></html>";
        assert!(matches!(catalogue(page), Err(StoreError::Garbled(_))));
    }

    /// Cut anywhere, a reply is an error or a shorter list, and never a panic.
    #[test]
    fn a_reply_cut_short_never_panics() {
        let reply = worked(&[app("1", "Game", 1), app("2", "Other", 1)]);
        for end in 0..reply.len() {
            if let Ok(titles) = catalogue(&reply[..end]) {
                assert!(titles.len() < 2, "cut at {end}");
            }
        }
    }

    #[test]
    fn the_refs_skip_the_empty_slots() {
        let disk = Writer::default()
            .varint(1, 1)
            .bytes(2, b"disk_0.dsk")
            .bytes(3, b"token")
            .varint(6, 89_600)
            .finish();
        let empty = Writer::default().finish();
        let command = Writer::default()
            .varint(1, 3)
            .bytes(2, b"command.CMD")
            .varint(6, 4_485)
            .finish();
        let got = refs(&worked(&[disk, empty.clone(), empty, command])).unwrap();
        assert_eq!(
            got,
            vec![
                FileRef {
                    kind: Kind::Disk,
                    name: "disk_0.dsk".into(),
                    size: 89_600
                },
                FileRef {
                    kind: Kind::Command,
                    name: "command.CMD".into(),
                    size: 4_485
                },
            ]
        );
    }

    #[test]
    fn the_files_skip_the_empty_slots() {
        let command = Writer::default()
            .varint(1, 3)
            .bytes(2, b"command.CMD")
            .bytes(3, &[0x01, 0x03, 0x00, 0x52, 0xC9])
            .finish();
        let empty = Writer::default().varint(1, 0).finish();
        let got = files(&worked(&[empty, command])).unwrap();
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].kind, Kind::Command);
        assert_eq!(got[0].data, [0x01, 0x03, 0x00, 0x52, 0xC9]);
    }

    #[test]
    fn a_thumbnail_is_asked_for_small_and_as_a_png() {
        let t = |urls: &[&str]| Title {
            screenshots: urls.iter().map(|u| u.to_string()).collect(),
            ..Title::default()
        };
        let want = "https://lh3.googleusercontent.com/-Ab_9=s160-rp";
        assert_eq!(
            t(&["https://lh3.googleusercontent.com/-Ab_9=s800"])
                .thumbnail()
                .as_deref(),
            Some(want)
        );
        // With no size given, one is added.
        assert_eq!(
            t(&["https://lh3.googleusercontent.com/-Ab_9"])
                .thumbnail()
                .as_deref(),
            Some(want)
        );
        // The first screenshot that can be trusted is the one used.
        assert_eq!(
            t(&[
                "http://example.com/x.png",
                "https://lh3.googleusercontent.com/-Ab_9=s800"
            ])
            .thumbnail()
            .as_deref(),
            Some(want)
        );
        assert_eq!(t(&[]).thumbnail(), None);
    }

    /// Nothing but a plain picture name on the picture server is passed on.
    #[test]
    fn a_thumbnail_url_that_could_mislead_is_refused() {
        for url in [
            "http://lh3.googleusercontent.com/abc=s800",
            "https://example.com/abc=s800",
            "https://lh3.googleusercontent.com.example.com/abc",
            "https://lh3.googleusercontent.com/",
            "https://lh3.googleusercontent.com/a'b=s800",
            "https://lh3.googleusercontent.com/a b",
            "https://lh3.googleusercontent.com/a/b",
            "https://lh3.googleusercontent.com/a?b=c",
            "https://lh3.googleusercontent.com/abc=s800;rm",
            "https://lh3.googleusercontent.com/abc=",
            "--output /etc/passwd",
        ] {
            let title = Title {
                screenshots: vec![url.into()],
                ..Title::default()
            };
            assert_eq!(title.thumbnail(), None, "{url}");
        }
    }
}
