//! platform-gen: the platform's class shapes (docs/APK.md "The platform's shape") from the SDK's compile-time stubs, as toka/src/dex/platform.txt.
//!
//! usage: platform-gen <android.jar> <out.txt>
//!
//! An app's DEX names the platform's classes and never says what they extend: an app class under android.widget.FrameLayout is a ViewGroup and a View, and `instanceof ViewGroup` must say so, so toka needs each platform class's superclass and interfaces.
//! The SDK's android.jar (a developer's build tool, never shipped) holds them as class files; this reads only each public class's name, its flags, its superclass and its interfaces (the JVM class file's header and constant pool), the API's shape and nothing of its code.
//! One line per class, sorted: `c` (a class) or `i` (an interface), its descriptor, its superclass's (`-` for none), then each interface's, then for an interface each abstract method's selector (`onClick(Landroid/view/View;)V`: a class that implements it gives these, and the platform calls them), space-separated.

use std::io::Read;
use std::process::exit;

/// A class file's header: its name, whether it is an interface, its superclass, its interfaces, and for an interface its abstract methods' selectors (JVM spec 4.1, 4.6); None for a class that is not public.
fn header(b: &[u8]) -> Result<Option<(String, bool, Option<String>, Vec<String>, Vec<String>)>, String> {
    let u8_at = |at: usize| b.get(at).copied().ok_or("a class file cut short");
    let u16_at = |at: usize| -> Result<usize, String> { Ok((usize::from(u8_at(at)?) << 8) | usize::from(u8_at(at + 1)?)) };
    if b.get(0..4) != Some(&[0xCA, 0xFE, 0xBA, 0xBE]) {
        return Err("not a class file".into());
    }
    let n = u16_at(8)?;
    // Each constant's place: a Utf8's text, a Class's name index.
    let mut utf8: Vec<Option<String>> = vec![None; n];
    let mut class: Vec<usize> = vec![0; n];
    let mut at = 10;
    let mut k = 1;
    while k < n {
        let tag = u8_at(at)?;
        match tag {
            1 => {
                let len = u16_at(at + 1)?;
                let bytes = b.get(at + 3..at + 3 + len).ok_or("a Utf8 constant cut short")?;
                utf8[k] = Some(String::from_utf8_lossy(bytes).into_owned());
                at += 3 + len;
            }
            7 => {
                class[k] = u16_at(at + 1)?;
                at += 3;
            }
            8 | 16 | 19 | 20 => at += 3,
            15 => at += 4,
            3 | 4 | 9 | 10 | 11 | 12 | 17 | 18 => at += 5,
            // A long or a double takes two slots of the pool.
            5 | 6 => {
                at += 9;
                k += 1;
            }
            t => return Err(format!("constant pool tag {t}")),
        }
        k += 1;
    }
    let access = u16_at(at)?;
    let name_of = |c: usize| -> Result<String, String> { utf8.get(*class.get(c).ok_or("a class index past the pool")?).cloned().flatten().ok_or_else(|| "a class's name is no Utf8".into()) };
    let this = name_of(u16_at(at + 2)?)?;
    let sup = u16_at(at + 4)?;
    let sup = if sup == 0 { None } else { Some(name_of(sup)?) };
    let count = u16_at(at + 6)?;
    let mut ifaces = vec![];
    for j in 0..count {
        ifaces.push(name_of(u16_at(at + 8 + 2 * j)?)?);
    }
    // ACC_PUBLIC; ACC_INTERFACE.
    if access & 0x0001 == 0 {
        return Ok(None);
    }
    let iface = access & 0x0200 != 0;
    let mut abstracts = vec![];
    if iface {
        let text = |k: usize| utf8.get(k).cloned().flatten().ok_or_else(|| format!("constant {k} is no Utf8"));
        // Past the fields (each: flags, name, descriptor, attributes) to the methods; every attribute skipped by its length.
        let mut p = at + 8 + 2 * count;
        let skip_member = |p: &mut usize| -> Result<(usize, usize, usize), String> {
            let (flags, name, desc) = (u16_at(*p)?, u16_at(*p + 2)?, u16_at(*p + 4)?);
            let attrs = u16_at(*p + 6)?;
            *p += 8;
            for _ in 0..attrs {
                let len = (u16_at(*p + 2)? << 16) | u16_at(*p + 4)?;
                *p += 6 + len;
            }
            Ok((flags, name, desc))
        };
        let fields = u16_at(p)?;
        p += 2;
        for _ in 0..fields {
            skip_member(&mut p)?;
        }
        let methods = u16_at(p)?;
        p += 2;
        for _ in 0..methods {
            let (flags, name, desc) = skip_member(&mut p)?;
            // ACC_ABSTRACT: an interface's method a class must give (a default or static method has code).
            if flags & 0x0400 != 0 {
                abstracts.push(format!("{}{}", text(name)?, text(desc)?));
            }
        }
        abstracts.sort();
    }
    Ok(Some((this, iface, sup, ifaces, abstracts)))
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() != 3 {
        eprintln!("usage: platform-gen <android.jar> <out.txt>");
        exit(2);
    }
    let raw = std::fs::read(&args[1]).unwrap_or_else(|e| {
        eprintln!("platform-gen: {}: {e}", args[1]);
        exit(2)
    });
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(raw)).unwrap_or_else(|e| {
        eprintln!("platform-gen: {}: {e}", args[1]);
        exit(1)
    });
    let mut lines = vec![];
    for k in 0..zip.len() {
        let mut f = zip.by_index(k).unwrap();
        let name = f.name().map(|n| n.to_string()).unwrap_or_default();
        if !name.ends_with(".class") {
            continue;
        }
        let mut b = vec![];
        f.read_to_end(&mut b).unwrap();
        match header(&b) {
            Ok(Some((this, iface, sup, ifaces, abstracts))) => {
                let d = |n: &str| format!("L{n};");
                let mut line = format!("{} {} {}", if iface { 'i' } else { 'c' }, d(&this), sup.as_deref().filter(|_| !iface).map_or("-".to_string(), d));
                for i in &ifaces {
                    line.push(' ');
                    line.push_str(&d(i));
                }
                for m in &abstracts {
                    line.push(' ');
                    line.push_str(m);
                }
                lines.push(line);
            }
            Ok(None) => {}
            Err(e) => {
                eprintln!("platform-gen: {name}: {e}");
                exit(1)
            }
        }
    }
    lines.sort_by(|a, b| a[2..].cmp(&b[2..]));
    let mut out = lines.join("\n");
    out.push('\n');
    std::fs::write(&args[2], out).unwrap_or_else(|e| {
        eprintln!("platform-gen: {}: {e}", args[2]);
        exit(2)
    });
    eprintln!("platform-gen: {} public classes and interfaces", lines.len());
}
