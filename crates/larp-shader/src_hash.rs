//! The translator's sources as the shader cache keys on them: each file's code as tokens,
//! without its comments, its doc comments and its items under `#[cfg(test)]`, which no
//! translation reads. Used by the build scripts of larp-shader (its core and scoped sources,
//! `source_digests.rs` in `OUT_DIR`) and of larp-gpu (`shader_cache.rs`,
//! `LARP_SHADER_CACHE_SOURCE`), and by larp-shader's tests, which check the build's digests
//! against `larp_shader::sources`' own texts. A change to those parts alone keeps the translations
//! on disk; any other change to a token gives a new key (ported from iceboerg00/larp-amd
//! 3be4257).
//!
//! Left out too is the code of the mesh emulation ([`GATED`]), which runs on a card without mesh
//! shaders alone: the keys of every other card do not depend on it. That mode's own keys take it
//! ([`digest_gated`]).

use std::fmt::Write as _;

use proc_macro2::{Delimiter, Spacing, TokenStream, TokenTree};

/// The macros around code of the mesh emulation (`larp_shader::emit::mesh_emulated`): their
/// definitions and their calls in braces are no part of a canonical form. `when_mesh_emulated!`
/// puts its body behind that switch itself, and `mesh_emulation_items!` holds items only such
/// bodies name, so what they hold changes no translation while the switch is off.
pub const GATED: [&str; 2] = ["when_mesh_emulated", "mesh_emulation_items"];

/// The canonical form of a Rust source file: its tokens, one a line, without comments (no
/// token), doc comments (`#[doc]` attributes), items, impl items and trait items under
/// `#[cfg(test)]`, and the [`GATED`] macros. Whitespace and layout do not show. `Err` if the
/// file does not parse.
pub fn canonical(text: &str) -> Result<String, String> {
    canonical_of(text, false)
}

/// [`canonical`], with the [`GATED`] macros and what they hold where `gated`.
fn canonical_of(text: &str, gated: bool) -> Result<String, String> {
    let mut file = syn::parse_file(text).map_err(|e| e.to_string())?;
    strip_items(&mut file.items);
    let mut out = String::new();
    write_tokens(&mut out, quote::ToTokens::to_token_stream(&file), gated);
    Ok(out)
}

/// What a file adds to a digest: its canonical form ([`canonical`]), or, for a file that does
/// not parse, its text, as a change to any byte of it would.
pub fn body(text: &str) -> String {
    canonical(text).unwrap_or_else(|_| format!("unparsed\n{text}"))
}

/// The digest of `texts` in this order: each one's [`body`], with its length before it.
pub fn digest_all<'a>(texts: impl IntoIterator<Item = &'a str>) -> [u8; 32] {
    let mut hash = blake3::Hasher::new();
    for text in texts {
        let body = body(text);
        hash.update(&(body.len() as u64).to_le_bytes());
        hash.update(body.as_bytes());
    }
    *hash.finalize().as_bytes()
}

/// The digest of `texts` in this order, the [`GATED`] code in them included: what the
/// translations of the mesh emulation are keyed by.
pub fn digest_gated<'a>(texts: impl IntoIterator<Item = &'a str>) -> [u8; 32] {
    let mut hash = blake3::Hasher::new();
    for text in texts {
        let body = canonical_of(text, true).unwrap_or_else(|_| format!("unparsed\n{text}"));
        hash.update(&(body.len() as u64).to_le_bytes());
        hash.update(body.as_bytes());
    }
    *hash.finalize().as_bytes()
}

/// The digest of one file's [`body`].
pub fn digest_one(text: &str) -> [u8; 32] {
    *blake3::hash(body(text).as_bytes()).as_bytes()
}

/// Whether an attribute is exactly `#[cfg(test)]`. Any other condition (`not(test)`,
/// `all(test, ..)`) keeps its item: kept, a test-only item costs a new key at most, while one
/// dropped that is not test-only could keep a translation its change made wrong.
fn is_cfg_test(attr: &syn::Attribute) -> bool {
    attr.path().is_ident("cfg") && attr.parse_args::<syn::Ident>().is_ok_and(|id| id == "test")
}

fn item_attrs(item: &syn::Item) -> &[syn::Attribute] {
    use syn::Item::*;
    match item {
        Const(i) => &i.attrs,
        Enum(i) => &i.attrs,
        ExternCrate(i) => &i.attrs,
        Fn(i) => &i.attrs,
        ForeignMod(i) => &i.attrs,
        Impl(i) => &i.attrs,
        Macro(i) => &i.attrs,
        Mod(i) => &i.attrs,
        Static(i) => &i.attrs,
        Struct(i) => &i.attrs,
        Trait(i) => &i.attrs,
        TraitAlias(i) => &i.attrs,
        Type(i) => &i.attrs,
        Union(i) => &i.attrs,
        Use(i) => &i.attrs,
        _ => &[],
    }
}

fn impl_item_attrs(item: &syn::ImplItem) -> &[syn::Attribute] {
    match item {
        syn::ImplItem::Const(i) => &i.attrs,
        syn::ImplItem::Fn(i) => &i.attrs,
        syn::ImplItem::Type(i) => &i.attrs,
        syn::ImplItem::Macro(i) => &i.attrs,
        _ => &[],
    }
}

fn trait_item_attrs(item: &syn::TraitItem) -> &[syn::Attribute] {
    match item {
        syn::TraitItem::Const(i) => &i.attrs,
        syn::TraitItem::Fn(i) => &i.attrs,
        syn::TraitItem::Type(i) => &i.attrs,
        syn::TraitItem::Macro(i) => &i.attrs,
        _ => &[],
    }
}

/// Drops the items under `#[cfg(test)]`, in modules, impls and traits too.
fn strip_items(items: &mut Vec<syn::Item>) {
    items.retain(|item| !item_attrs(item).iter().any(is_cfg_test));
    for item in items.iter_mut() {
        match item {
            syn::Item::Mod(m) => {
                if let Some((_, inner)) = &mut m.content {
                    strip_items(inner);
                }
            }
            syn::Item::Impl(i) => i.items.retain(|item| !impl_item_attrs(item).iter().any(is_cfg_test)),
            syn::Item::Trait(t) => t.items.retain(|item| !trait_item_attrs(item).iter().any(is_cfg_test)),
            _ => {}
        }
    }
}

/// The tokens one a line, groups as their brackets around their tokens, without doc attributes
/// ([`doc_attribute_len`]) and, unless `gated`, without [`GATED`] macros ([`gated_len`]). Written
/// token by token, not by `TokenStream`'s own printing, whose spacing may change with
/// proc-macro2's version.
fn write_tokens(out: &mut String, tokens: TokenStream, gated: bool) {
    let trees: Vec<TokenTree> = tokens.into_iter().collect();
    let mut at = 0;
    while at < trees.len() {
        if let Some(len) = doc_attribute_len(&trees[at..]) {
            at += len;
            continue;
        }
        if !gated && let Some(len) = gated_len(&trees[at..]) {
            at += len;
            continue;
        }
        match &trees[at] {
            TokenTree::Group(group) => {
                let (open, close) = match group.delimiter() {
                    Delimiter::Parenthesis => ("(", ")"),
                    Delimiter::Brace => ("{", "}"),
                    Delimiter::Bracket => ("[", "]"),
                    Delimiter::None => ("<none>", "</none>"),
                };
                let _ = writeln!(out, "{open}");
                write_tokens(out, group.stream(), gated);
                let _ = writeln!(out, "{close}");
            }
            TokenTree::Ident(ident) => {
                let _ = writeln!(out, "i {ident}");
            }
            TokenTree::Punct(punct) => {
                let joint = if punct.spacing() == Spacing::Joint { " joint" } else { "" };
                let _ = writeln!(out, "p {}{joint}", punct.as_char());
            }
            TokenTree::Literal(literal) => {
                let _ = writeln!(out, "l {literal}");
            }
        }
        at += 1;
    }
}

/// The length of a [`GATED`] macro's call in braces, or of its definition, at the start of
/// `trees`, if one is there.
fn gated_len(trees: &[TokenTree]) -> Option<usize> {
    let ident = |at: usize| match trees.get(at) {
        Some(TokenTree::Ident(ident)) => Some(ident.to_string()),
        _ => None,
    };
    let bang = |at: usize| matches!(trees.get(at), Some(TokenTree::Punct(p)) if p.as_char() == '!');
    let braces =
        |at: usize| matches!(trees.get(at), Some(TokenTree::Group(g)) if g.delimiter() == Delimiter::Brace);
    let named = |at: usize| ident(at).is_some_and(|name| GATED.contains(&name.as_str()));
    if named(0) && bang(1) && braces(2) {
        Some(3)
    } else if ident(0).is_some_and(|name| name == "macro_rules") && bang(1) && named(2) && braces(3) {
        Some(4)
    } else {
        None
    }
}

/// The length of a doc attribute (`#[doc ..]` or `#![doc ..]`, what `///` and `//!` comments
/// are) at the start of `trees`, if one is there.
fn doc_attribute_len(trees: &[TokenTree]) -> Option<usize> {
    match trees.first()? {
        TokenTree::Punct(p) if p.as_char() == '#' => {}
        _ => return None,
    }
    let at = match trees.get(1)? {
        TokenTree::Punct(p) if p.as_char() == '!' => 2,
        _ => 1,
    };
    let TokenTree::Group(group) = trees.get(at)? else { return None };
    if group.delimiter() != Delimiter::Bracket {
        return None;
    }
    match group.stream().into_iter().next() {
        Some(TokenTree::Ident(ident)) if ident == "doc" => Some(at + 1),
        _ => None,
    }
}
