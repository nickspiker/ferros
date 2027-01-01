//! zenith.fgtw.org's Worker (owner, 2027-01-01): the Zenith puck's picture source, docs/SERVICES.md section 9.
//! - `/blocks/<hash>.vsf` (GET): one block, named by its document's hash in hex (std/sat `block`). A block never changes, so it is kept in Cloudflare's cache for good and the baker sends each one out once a cache.
//! - `/spans/<name>.vsf` (GET): one face's list, which the baker writes again at every scan. Kept for 32 s, so a crowd asking at once is one fetch from the baker.
//! The baker's own address is the secret ORIGIN and no device learns it.
//! Nothing here signs yet: the lists are served as the baker made them, and a device checks each block against its hash in the list, as it did against the baker directly.
//! Plain HTTP as the rest of the host: the puck speaks no TLS.

use worker::*;

/// How long a list is served from the cache, in seconds.
/// A bird scans every ten minutes, so a list at most 32 s old costs a device nothing it could see.
const LIST_AGE: u32 = 1 << 5;

/// What a path asks for.
enum Ask {
    Block,
    List,
}

/// A request's path read as one of the two things served; anything else is refused before the baker is asked.
/// This is outside input: only these two shapes ever reach the baker, so nobody can walk its folders thru this name.
fn ask(path: &str) -> Option<Ask> {
    let path = path.strip_suffix(".vsf")?;
    if let Some(hash) = path.strip_prefix("/blocks/") {
        let hex = hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
        return hex.then_some(Ask::Block);
    }
    let name = path.strip_prefix("/spans/")?;
    let spelled = !name.is_empty() && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
    spelled.then_some(Ask::List)
}

#[event(fetch)]
async fn fetch(req: Request, env: Env, ctx: Context) -> Result<Response> {
    if req.method() != Method::Get {
        return Response::error("Not found", 404);
    }
    let path = req.path();
    let Some(what) = ask(&path) else {
        return Response::error("Not found", 404);
    };
    // The cache's key is the path alone under this name: a query or a header of the asker's changes nothing served.
    let key = format!("http://zenith.fgtw.org{path}");
    let cache = Cache::default();
    if let Some(held) = cache.get(key.as_str(), false).await? {
        return Ok(held);
    }
    let origin = env.secret("ORIGIN")?.to_string();
    let mut got = Fetch::Url(Url::parse(&format!("{origin}{path}"))?).send().await?;
    if got.status_code() != 200 {
        // The baker's own refusals are passed on as what they are and never kept: a block not there yet is there at the next ask.
        let status = if got.status_code() == 404 { 404 } else { 502 };
        return Response::error(if status == 404 { "Not found" } else { "The baker does not answer" }, status);
    }
    let bytes = got.bytes().await?;
    let keep = match what {
        Ask::Block => "public, max-age=31536000, immutable".to_string(),
        Ask::List => format!("public, max-age={LIST_AGE}"),
    };
    let answer = |bytes: Vec<u8>| -> Result<Response> {
        let mut headers = Headers::new();
        headers.set("Content-Type", "application/vnd.vsf")?;
        headers.set("Cache-Control", &keep)?;
        Ok(Response::from_bytes(bytes)?.with_headers(headers))
    };
    let kept = answer(bytes.clone())?;
    ctx.wait_until(async move {
        let _ = cache.put(key.as_str(), kept).await;
    });
    answer(bytes)
}
