//! Multidex (docs/APK.md "Keep"): an APK's classes.dex, classes2.dex, ... read as one program.
//!
//! Each file was parsed and checked on its own (mod.rs `parse`, every check it makes); here their tables are merged into one: the strings, types, protos, fields and methods each sorted and made unique (binary searches, never a hash table), every class definition's indices moved to the merged tables, and a class two files both define refused.
//! The instructions are left as each file wrote them: their indices name their own file's tables, and `Code::pool` with `Dex::pools` takes them to the merged ones (`Dex::insn_index`).
//! So a reference is resolved against every file's classes before it counts as the platform's: a class in classes3.dex extending one in classes.dex is an app class's chain.

use super::{ClassDef, Dex, DexString, EncodedField, EncodedMethod, FieldId, MethodId, Pool, Proto, Value};

/// Each item's place in the sorted, unique `merged`.
/// WHY the `expect`: every key was put into `merged` before it was sorted and made unique, so each is found.
fn places<K: Ord>(keys: &[K], merged: &[K]) -> Vec<u32> {
    keys.iter().map(|k| merged.binary_search(k).expect("every key is in the merged table") as u32).collect()
}

/// The sorted, unique union of every file's keys.
fn union<K: Ord + Clone>(each: &[Vec<K>]) -> Vec<K> {
    let mut all: Vec<K> = each.iter().flatten().cloned().collect();
    all.sort_unstable();
    all.dedup();
    all
}

/// The files of one program merged into one `Dex`; one file is returned as it stands.
pub fn merge(mut files: Vec<Dex>) -> Result<Dex, String> {
    if files.len() == 1 {
        return Ok(files.pop().unwrap());
    }
    // Strings, by their UTF-16 code units.
    let units: Vec<Vec<Vec<u16>>> = files.iter().map(|d| d.strings.iter().map(|s| s.units.clone()).collect()).collect();
    let all_units = union(&units);
    let string_at: Vec<Vec<u32>> = units.iter().map(|u| places(u, &all_units)).collect();
    // Each merged string's text and exactness from the first file that has it.
    let mut strings: Vec<Option<DexString>> = vec![None; all_units.len()];
    for (f, d) in files.iter().enumerate() {
        for (k, s) in d.strings.iter().enumerate() {
            let slot = &mut strings[string_at[f][k] as usize];
            if slot.is_none() {
                *slot = Some(s.clone());
            }
        }
    }
    let strings: Vec<DexString> = strings.into_iter().map(|s| s.unwrap()).collect();

    // Types, by their descriptor's merged string.
    let type_keys: Vec<Vec<u32>> = files.iter().enumerate().map(|(f, d)| d.types.iter().map(|&s| string_at[f][s as usize]).collect()).collect();
    let types = union(&type_keys);
    let type_at: Vec<Vec<u32>> = type_keys.iter().map(|k| places(k, &types)).collect();

    // Protos, by (return, parameters, shorty).
    let proto_keys: Vec<Vec<(u32, Vec<u32>, u32)>> = files
        .iter()
        .enumerate()
        .map(|(f, d)| d.protos.iter().map(|p| (type_at[f][p.ret as usize], p.params.iter().map(|&t| type_at[f][t as usize]).collect(), string_at[f][p.shorty as usize])).collect())
        .collect();
    let proto_union = union(&proto_keys);
    let proto_at: Vec<Vec<u32>> = proto_keys.iter().map(|k| places(k, &proto_union)).collect();
    let protos: Vec<Proto> = proto_union.into_iter().map(|(ret, params, shorty)| Proto { shorty, ret, params }).collect();

    // Fields, by (class, name, type); methods, by (class, name, proto): the format's own orders.
    let field_keys: Vec<Vec<(u32, u32, u32)>> = files.iter().enumerate().map(|(f, d)| d.fields.iter().map(|x| (type_at[f][x.class as usize], string_at[f][x.name as usize], type_at[f][x.ty as usize])).collect()).collect();
    let field_union = union(&field_keys);
    let field_at: Vec<Vec<u32>> = field_keys.iter().map(|k| places(k, &field_union)).collect();
    let fields: Vec<FieldId> = field_union.into_iter().map(|(class, name, ty)| FieldId { class, ty, name }).collect();
    let method_keys: Vec<Vec<(u32, u32, u32)>> = files.iter().enumerate().map(|(f, d)| d.methods.iter().map(|x| (type_at[f][x.class as usize], string_at[f][x.name as usize], proto_at[f][x.proto as usize])).collect()).collect();
    let method_union = union(&method_keys);
    let method_at: Vec<Vec<u32>> = method_keys.iter().map(|k| places(k, &method_union)).collect();
    let methods: Vec<MethodId> = method_union.into_iter().map(|(class, name, proto)| MethodId { class, proto, name }).collect();

    // The class definitions, each file's in its order, every index moved; a class two files define is refused.
    let mut classes: Vec<ClassDef> = vec![];
    let mut defined: Vec<(u32, usize)> = vec![];
    for (f, d) in files.iter().enumerate() {
        let (s, t, fi, m) = (&string_at[f], &type_at[f], &field_at[f], &method_at[f]);
        let field = |e: &EncodedField| EncodedField { field: fi[e.field as usize], access: e.access };
        let method = |e: &EncodedMethod| {
            let code = e.code.as_ref().map(|c| {
                let mut c = c.clone();
                c.pool = f as u32;
                for h in &mut c.handlers {
                    for (ty, _) in &mut h.catches {
                        *ty = t[*ty as usize];
                    }
                }
                c
            });
            EncodedMethod { method: m[e.method as usize], access: e.access, code }
        };
        for c in &d.classes {
            let class = t[c.class as usize];
            defined.push((class, f));
            classes.push(ClassDef {
                class,
                access: c.access,
                superclass: c.superclass.map(|x| t[x as usize]),
                interfaces: c.interfaces.iter().map(|&x| t[x as usize]).collect(),
                source_file: c.source_file.map(|x| s[x as usize]),
                static_fields: c.static_fields.iter().map(field).collect(),
                instance_fields: c.instance_fields.iter().map(field).collect(),
                direct_methods: c.direct_methods.iter().map(method).collect(),
                virtual_methods: c.virtual_methods.iter().map(method).collect(),
                static_values: c
                    .static_values
                    .iter()
                    .map(|v| match *v {
                        Value::String(x) => Value::String(s[x as usize]),
                        Value::Type(x) => Value::Type(t[x as usize]),
                        other => other,
                    })
                    .collect(),
            });
        }
    }
    defined.sort_unstable();
    if let Some(w) = defined.windows(2).find(|w| w[0].0 == w[1].0) {
        let desc = &strings[types[w[0].0 as usize] as usize].text;
        return Err(format!("{desc} is defined in two DEX files of the program (classes{} and classes{})", file_name(w[0].1), file_name(w[1].1)));
    }
    let pools = (0..files.len())
        .map(|f| Pool { strings: string_at[f].clone(), types: type_at[f].clone(), protos: proto_at[f].clone(), fields: field_at[f].clone(), methods: method_at[f].clone() })
        .collect();
    let first = &files[0];
    Ok(Dex { version: files.iter().map(|d| d.version).max().unwrap(), checksum: first.checksum, signature: first.signature, strings, types, protos, fields, methods, classes, pools })
}

/// A file's name's numeral as an APK names it: classes.dex is the first (none), then 2, 3, ...
fn file_name(f: usize) -> String {
    if f == 0 { ".dex".into() } else { format!("{}.dex", f + 1) }
}
