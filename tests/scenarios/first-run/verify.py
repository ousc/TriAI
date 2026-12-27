"""Check the dual-repository scenario with an independent byte oracle."""
from base64 import b64decode
from desktop_capture import commit, identifier, nat, require


def verify(run):
    empty = run.take("empty")
    require(empty["release"] is None and empty["repositories"] == [], "dirty first launch")
    root = run.take("add_root")
    dependency = run.take("add_dependency")
    require(identifier(root["repository"]) != identifier(dependency["repository"]), "one repository")
    for repo in (root, dependency):
        commit(repo["commit"])
        identifier(repo["branch"])
    binding = run.take("bind")
    require(binding["root"] == root["commit"] and binding["dependency"] == dependency["commit"]
            and binding["slot"], "unlocked mount")
    release = identifier(run.take("published")["release"])
    indexed = run.take("index_ready", release)
    require(indexed["coverage"] == "complete" and identifier(indexed["index_generation"]), "incomplete index")
    offline = run.take("offline", release)
    require(offline["network"] is False and set(offline["moved"]) ==
            {root["repository"], dependency["repository"]}, "not detached")
    source = run.artifact(offline["original"]).read_bytes()
    search = run.take("search", release)
    require(search["index_generation"] == indexed["index_generation"] and
            search["coverage"] == "complete", "stale index")
    calls = run.take("calls", release)
    require(search["entity"] == calls["caller"] and calls["generation"] == identifier(search["generation"])
            and calls["repository"] == dependency["repository"], "wrong dependency")
    detail = run.take("honey", release)
    require(detail["generation"] == calls["generation"] and detail["honey_id"] == calls["honey_id"]
            and detail["relation"] == "R18" and detail["args"] ==
            [calls["target"], calls["site"], calls["callee"]] and detail["member"] is True, "wrong call")
    projection = run.honey(detail)
    _, owner = run.explain(run.artifact(detail["package"]), release, "R14",
                           [nat(calls[key]) for key in ("target", "caller", "site")])
    require(owner is True, "wrong call owner")
    run.replay(run.take("archive_replay", release), detail)
    span = run.take("source", release)
    lo, hi = nat(span["start"]), nat(span["end"])
    require(0 <= lo < hi <= len(source), "invalid original span")
    require(run.artifact(span["selected"]).read_bytes() == source[lo:hi], "wrong highlighted bytes")
    require(any(obj == span["object"] and b64decode(data, validate=True) == source
                for obj, data in projection["objects"]), "unrelated object")
    require(any(obj == span["object"] and start <= lo and hi <= end
                for _, obj, start, end, _ in projection["sources"]), "span not covered by honey")
    missing = run.take("remove_archive", release)
    require(missing["object"] == span["object"], "removed wrong archive")
    error = run.take("source_failed", release)
    require(set(error) == {"step", "workspace", "release", "object", "error", "bytes", "working_tree_reads"}
            and error["object"] == span["object"] and error["error"] == "BAD_SOURCE"
            and all(type(error[k]) is int and error[k] == 0 for k in ("bytes", "working_tree_reads")),
            "unexpected fallback")
    restored = run.take("restore_archive", release)
    require(restored["selected"] == span["selected"] and restored["network"] is False,
            "archive recovery failed")
