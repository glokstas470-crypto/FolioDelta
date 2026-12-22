#!/usr/bin/env python3
"""Build the optional full-projection auditor without adding an installed application command."""
import pathlib,subprocess, tempfile, shutil, json
root=pathlib.Path(__file__).resolve().parents[1]
with tempfile.TemporaryDirectory(prefix='fd-oracle-build-') as td:
    d=pathlib.Path(td)
    # Resolve vendored path dependencies relative to the throwaway manifest too.
    if (root/'vendor').is_dir():
        shutil.copytree(root/'vendor', d/'vendor')
    spec=(root/'Cargo.toml').read_text().split('[[bin]]',1)[0]
    spec+='\n[[bin]]\nname="fd-qa-projector"\npath='+json.dumps(str(root/'tests/support/projector.rs'))+'\n'
    (d/'Cargo.toml').write_text(spec);shutil.copy2(root/'Cargo.lock',d/'Cargo.lock')
    subprocess.run(['cargo','build','--release','--locked','--offline','--manifest-path',str(d/'Cargo.toml'),'--target-dir',str(root/'target'),'--bin','fd-qa-projector'],check=True)
print(root/'target/release/fd-qa-projector')
