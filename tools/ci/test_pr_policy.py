"""Mutate only in-memory strings. No runner, credentials, network or shell needed."""
import unittest

from pr_policy import COMMANDS, DIRECT, DOWNLOADS, EVENTS, PINS, WORKFLOWS, accepts, audit

FILES = {name:(WORKFLOWS/(name+".yml")).read_text(encoding="utf-8") for name in EVENTS}


class Policy(unittest.TestCase):
    def reject(self,source,replacement,name="checks"):
        text = FILES[name]
        self.assertIn(source,text)
        with self.assertRaises(ValueError):
            audit(name,text.replace(source,replacement,1))

    def test_checked_in_definitions(self):
        for name,text in FILES.items():
            with self.subTest(name=name):
                audit(name,text)

    def test_pr_scope(self):
        for source,replacement in [
            ("pull_request:","pull_request_target:"),
            ("pull_request:","pull_request:\n    paths: [docs/**]"),
            ("merge_group:","workflow_run:"),("workflow_call:","workflow_dispatch:"),
            ("branches: [main]","branches: ['*']"),
            ("permissions:","permissions: write-all\npermissions:"),
            ("contents: read","contents: read\n  id-token: write"),
            ("contents: read","contents: read\n  checks: write"),
            ("runs-on: ubuntu-24.04","runs-on: self-hosted"),
            ("steps:","permissions: {contents: write}\n    steps:"),
            ("steps:","environment: protected-sign\n    steps:"),
            ("steps:","'environment': protected-sign\n    steps:"),
            ("steps:","env: {TOKEN: ${{ github.token }}}\n    steps:"),
            ("steps:","env: {TOKEN: ${{ secrets.TEST }}}\n    steps:"),
            ("./.github/workflows/native.yml","./.github/workflows/release.yml"),
            ("./.github/workflows/native.yml","./.github/workflows/native.yml\n    secrets: inherit"),
        ]:
            with self.subTest(source=source,replacement=replacement):
                self.reject(source,replacement)

    def test_action_scope_and_pin(self):
        for name,text in FILES.items():
            self.reject("persist-credentials: false","persist-credentials: true",name)
            self.reject("persist-credentials: false","persist-credentials: false\n          ref: main",name)
            for action,sha in PINS.items():
                if action+"@"+sha in text:
                    with self.subTest(name=name,action=action):
                        for alternate in ("main","0"*40,"f"*40):
                            self.reject(sha,alternate,name)
        self.reject("package-manager-cache: false","package-manager-cache: true")
        self.reject("pnpm/action-setup@","actions/cache@")
        self.reject("pattern: tri-${{ github.run_id }}-${{ github.run_attempt }}-*","pattern: tri-*")
        self.reject("path: ${{ runner.temp }}/output","path: .", "differential")

    def test_tool_hash_and_order(self):
        for filename,url,sha,tool in DOWNLOADS.values():
            with self.subTest(tool=tool):
                self.reject(sha,"f"*64)
                self.reject(url,url+"/other")
                self.reject("echo '"+sha,"# echo '"+sha)
                self.reject("curl -fsSL --retry 3 -o "+filename,
                            "tar -xzf "+filename+" "+tool+"\n          curl -fsSL --retry 3 -o "+filename+
                            " --insecure")

    def test_failure_cannot_be_hidden_by_comments_or_ignored_exit(self):
        for job in ("rust","frontend"):
            for step in COMMANDS[job]:
                for command in step.splitlines():
                    with self.subTest(job=job,command=command):
                        for replacement in ("echo "+command,"true # "+command,
                                            command+" || true",command+"; true"):
                            self.reject(command,replacement)
        self.reject("cargo test --locked --workspace","cargo test --workspace")
        self.reject("pnpm install --frozen-lockfile","pnpm install --no-frozen-lockfile")
        self.reject("- run: pnpm run test","- run: pnpm run test\n        if: false")
        self.reject("- run: pnpm run test","- run: pnpm run test\n        continue-on-error: true")
        self.reject("- run: cargo fmt","- shell: sh\n        run: cargo fmt")
        self.reject("shell: bash","shell: bash {0}")

    def test_dependencies_and_matrix(self):
        self.reject("needs: [lean, oracle]","needs: lean")
        self.reject("if: always()\n    needs:","if: success()\n    needs:")
        self.reject("native, differential]","native]")
        self.reject("toJSON(needs)","toJSON(github)")
        self.reject("jq -e 'keys","jq 'keys")
        self.reject('== "success"', '!= "failure"')
        self.reject("engine: [rust, native]","engine: [rust]","differential")
        self.reject("fail-fast: false","fail-fast: true","native")
        self.reject("macos-15-intel","macos-15","native")
        self.reject("contents: read","contents: write","native")
        self.reject("contents: read","contents: write","differential")

    def test_all_required_results_are_strict(self):
        ok = dict.fromkeys(DIRECT,"success")
        self.assertTrue(accepts(ok))
        self.assertFalse(accepts(dict(ok,extra="success")))
        for job in DIRECT:
            self.assertFalse(accepts({k:v for k,v in ok.items() if k!=job}))
            for state in ("failure","cancelled","skipped","neutral",None):
                self.assertFalse(accepts({**ok,job:state}))

    def test_errors_do_not_quote_untrusted_values(self):
        with self.assertRaises(ValueError) as failure:
            audit("checks",FILES["checks"].replace("contents: read","contents: EXAMPLE_PRIVATE_VALUE"))
        self.assertNotIn("EXAMPLE_PRIVATE_VALUE",str(failure.exception))


if __name__=="__main__":
    unittest.main()
