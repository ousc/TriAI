use super::*;

pub(super) fn safe(path: &str) -> bool {
    path.len() <= 4096 && path.split('/').count() <= 128 && path.split('/').all(|part| {
        !matches!(part, "" | "." | "..") && !part.eq_ignore_ascii_case(".git")
            && part.len() <= 255 && !part.contains(['\\', ':', '\u{fffd}'])
            && !part.chars().any(char::is_control)
    })
}

fn identifier(name: &str) -> bool {
    let mut chars = name.chars();
    chars.next().is_some_and(|c| c == '_' || c.is_alphabetic())
        && chars.all(|c| c == '_' || c.is_alphanumeric())
}

fn query(file: &File, link: &str) -> Query {
    if let Some(symbol) = link.strip_prefix("code:").filter(|s| identifier(s)) {
        return Query::Symbol(file.slot.clone(), symbol.into());
    }
    if let Some((relative, token)) = link.split_once('#').filter(|(_, t)| !t.is_empty()) {
        if relative.is_empty() { return Query::Anchor(file.clone(), token.into()); }
        let path = std::str::from_utf8(&file.path).unwrap_or_default();
        let mut parts: Vec<_> = path.split('/').collect();
        parts.pop();
        for part in relative.split('/') {
            match part {
                "." => {}
                ".." => if parts.pop().is_none() { return Query::Unknown(link.into()); },
                other => parts.push(other),
            }
        }
        let path = parts.join("/");
        if safe(&path) && path.ends_with(".md") {
            return Query::Anchor(File { slot: file.slot.clone(), path: path.into_bytes() }, token.into());
        }
    }
    Query::Unknown(link.into())
}

impl Index {
    fn target(&mut self, key: Query, target: Place) {
        self.reverse.insert(target.clone(), key.clone());
        self.hits.entry(key).or_default().insert(target);
    }

    pub(super) fn parse(
        &mut self, file: &File, hash: &str, bytes: &[u8], cancelled: &dyn Fn() -> bool,
    ) -> Result<(), Failure> {
        let text = std::str::from_utf8(bytes).map_err(|_| Failure::Invalid)?;
        let place = |r: std::ops::Range<usize>| Place {
            file: file.clone(), digest: hash.into(), start: r.start, end: r.end,
        };
        let mut containers = BTreeMap::new();
        for fragment in markdown::fragments(bytes).map_err(|_| Failure::Invalid)? {
            check(cancelled)?;
            if self.fragments.len() >= 100_000 { return Err(Failure::Invalid); }
            let span = place(fragment.bytes);
            if let Some(anchor) = fragment.anchor {
                self.target(Query::Anchor(file.clone(), anchor), span.clone());
            }
            containers.insert(span.start, span.clone());
            self.fragments.insert(span);
        }
        // Parse at document scope so reference-style destinations resolve
        // even when the definition occurs outside the referring paragraph.
        for (event, range) in Parser::new_ext(text, Options::ENABLE_HEADING_ATTRIBUTES).into_offset_iter() {
            check(cancelled)?;
            let key = match event {
                Event::Start(Tag::Link { dest_url, .. }) => query(file, &dest_url),
                Event::Code(s) if identifier(&s) => Query::Symbol(file.slot.clone(), s.into_string()),
                _ => continue,
            };
            let Some((_, owner)) = containers.range(..=range.start).next_back() else { continue };
            if owner.end < range.end { continue; }
            if self.reads.len() >= 100_000 { return Err(Failure::Invalid); }
            let span = place(range);
            self.subscribers.entry(key.clone()).or_default().insert(span.clone());
            self.reads.insert(span, (owner.clone(), key));
        }
        Ok(())
    }

    pub(super) fn declarations(
        &mut self, package: &Package, objects: &BTreeMap<&ObjectId, &[u8]>,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<(), Failure> {
        let occurrences: BTreeMap<&Nat, _> = package.dictionary.iter()
            .filter(|(_, kind, _)| kind == "occurrence").map(|(id, _, key)| (id, key)).collect();
        let mut hashes = BTreeMap::new();
        for ((table, args), object, lo, hi, producer) in &package.sources {
            if table != "rangeAt" { continue; }
            check(cancelled)?;
            let [occurrence, _, start, end] = args.as_slice() else { return Err(Failure::Build) };
            let [adapter, _]: [String; 2] = serde_json::from_str(producer).map_err(|_| Failure::Build)?;
            if adapter != super::super::NAME || lo != start || hi != end { return Err(Failure::Build); }
            let key = occurrences.get(occurrence).ok_or(Failure::Build)?;
            let [path, blob, local]: [String; 3] = serde_json::from_str(key).map_err(|_| Failure::Build)?;
            let [_, a, b, role, _]: [String; 5] = serde_json::from_str(&local).map_err(|_| Failure::Build)?;
            if role != "decl" { continue; }
            let (slot, path) = serde_json::from_str(&path).map_err(|_| Failure::Build)?;
            let file = File { slot, path };
            let bytes = objects.get(object).ok_or(Failure::Missing)?;
            let hash = hashes.entry(object).or_insert_with(|| digest(bytes));
            if blob != super::super::identity_key(&[hash.as_str()]) || lo.to_string() != a || hi.to_string() != b {
                return Err(Failure::Build);
            }
            let start = usize::try_from(&lo.0).map_err(|_| Failure::Build)?;
            let end = usize::try_from(&hi.0).map_err(|_| Failure::Build)?;
            let name = std::str::from_utf8(bytes.get(start..end).ok_or(Failure::Build)?)
                .map_err(|_| Failure::Build)?;
            let key = Query::Symbol(file.slot.clone(), name.into());
            if self.subscribers.contains_key(&key) {
                self.target(key, Place { file, digest: hash.clone(), start, end });
            }
        }
        Ok(())
    }
}
