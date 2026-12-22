#!/usr/bin/env python3
"""Offline component/notice verifier. --refresh replaces *only* generated inventory.

Python 3.11+. No Cargo build, no downloads, no registry credentials.
Use --registry-cache /path/to/CARGO_HOME/registry/cache for source-backed
verification, or --refresh to regenerate from the already-fetched archives.
"""
from __future__ import annotations
import argparse, hashlib, io, json, os, re, shutil, sys, tarfile, tempfile, tomllib, zipfile
from pathlib import Path, PurePosixPath

ROOT = Path(__file__).resolve().parents[1]
THIRD = ROOT / 'THIRD-PARTY'
NAMED = ('LICENSE','LICENCE','COPYING','COPYRIGHT','NOTICE','PATENTS','UNLICENSE')
CREDITS = {'AUTHORS','AUTHORS.TXT','AUTHORS.MD'}
MANIFEST = 'NOTICES-SHA256.txt'
def fail(s): raise ValueError(s)
def need(ok,s):
    if not ok: fail(s)
def digest(b): return hashlib.sha256(b).hexdigest()
def filehash(p):
    h=hashlib.sha256()
    with p.open('rb') as f:
        while b:=f.read(1<<20):h.update(b)
    return h.hexdigest()
def lock():
    data=tomllib.loads((ROOT/'Cargo.lock').read_text())['package']
    projects=[x for x in data if not x.get('source')]
    local={p['name']:p for p in projects}
    need(len(projects)==2 and set(local)=={'foliodelta','zim'} and local['zim']['version']=='0.5.0','recheck local package sources')
    need(tomllib.loads((ROOT/'Cargo.toml').read_text())['dependencies']['zim']=={'path':'vendor/zim-reader'},'recheck pinned local zim path')
    vm=tomllib.loads((ROOT/'vendor/zim-reader/Cargo.toml').read_text())['package']
    need(vm['name']=='zim' and vm['version']=='0.5.0' and vm['license']=='MIT OR Apache-2.0','recheck vendored manifest')
    ps={}
    for p in (x for x in data if x.get('source')):
        need(p['source']=='registry+https://github.com/rust-lang/crates.io-index','unreviewed non-crates.io source')
        tag=p['name']+'-'+p['version'];need(tag not in ps and '/' not in tag,'invalid or duplicate package')
        need(re.fullmatch('[0-9a-f]{64}',p['checksum']),f'{tag}: no registry checksum')
        ps[tag]=p
    return local['foliodelta']['version'],ps
def files(d):return {f.relative_to(d).as_posix():f for f in d.rglob('*') if f.is_file()}
def cache_file(base,tag):
    filename=tag+'.crate'
    found=[p for p in (base/filename,*base.glob('*/'+filename)) if p.is_file()]
    need(found,f'missing {filename}; explicitly run cargo fetch --locked first, then retry')
    return found[0]
def contents(t,m):
    handle=t.extractfile(m);need(handle is not None,f'bad archive entry {m.name}')
    return handle.read()
def verify_vendor(archive=None):
    root=ROOT/'vendor/zim-reader'
    metadata=THIRD/'vendored-zim-0.5.0.json'
    need(filehash(metadata)=='c36925713f68b4684eb334ae6d97e380c15164eecb6bd0c593da28c0c9580c26','vendored reference file inventory drift')
    hashes=json.loads(metadata.read_bytes())
    need(set(files(root))==set(hashes)|{'Cargo.toml','PROVENANCE.md'},'unreviewed or missing vendored content')
    for name,h in hashes.items():need(filehash(root/name)==h,'vendored file differs: '+name)
    if archive:
        need(filehash(archive)=='63cffa116b0aaebeb94142acd0ad39c63ee9f6180a5729e5c02036b73b4b082e','incorrect zim-0.5.0.crate')
        with tarfile.open(archive,'r:gz') as t:
            for name,h in hashes.items():need(digest(contents(t,t.getmember('zim-0.5.0/'+name)))==h,'vendor original differs: '+name)
def source_inventory(cache,packages):
    expected={};meta=[];mpl={}
    for tag,p in sorted(packages.items()):
        cf=cache_file(cache,tag);need(filehash(cf)==p['checksum'],f'{tag}: archive differs from Cargo.lock')
        with tarfile.open(cf,'r:gz') as t:
            members={}
            for m in t.getmembers():
                path=PurePosixPath(m.name)
                need(not path.is_absolute() and '..' not in path.parts and path.parts[0]==tag,f'{tag}: invalid member')
                if m.isfile():members[str(path.relative_to(tag))]=m
            manifest=tomllib.loads(contents(t,members['Cargo.toml']).decode())['package']
            need((manifest['name'],manifest['version'])==(p['name'],p['version']),f'{tag}: manifest identity mismatch')
            licensefile=manifest.get('license-file'); raw=manifest.get('license') or ('file:'+licensefile if licensefile else None)
            need(raw,f'{tag}: missing declared license; manual review required')
            picks={n:contents(t,m) for n,m in members.items() if PurePosixPath(n).name.upper().startswith(NAMED) or PurePosixPath(n).name.upper() in CREDITS or n==licensefile}
            def excerpt(dest,src,lines=None):
                b=contents(t,members[src])
                picks[dest]=b if lines is None else b''.join(b.splitlines(keepends=True)[:lines])
            if tag=='rsqlite-vfs-0.2.0':
                b=(THIRD/'additional/rsqlite-vfs-0.2.0-LICENSE.txt').read_bytes()
                need(digest(b)=='e1c1975c3474cce31722836f101a40ffaf1cc784e4d2f38ce3e77b9712934e78','upstream rsqlite-vfs license differs')
                picks['UPSTREAM-LICENSE']=b
            if tag=='selectors-0.41.0':excerpt('SOURCE-NOTICE.txt','lib.rs',3)
            if tag in ['winapi-i686-pc-windows-gnu-0.4.0','winapi-x86_64-pc-windows-gnu-0.4.0']:excerpt('SOURCE-NOTICE.txt','src/lib.rs',6)
            if p['name'] in ('libsqlite3-sys','sqlite-wasm-rs') and 'sqlite3/sqlite3.h' in members:excerpt('sqlite3/UPSTREAM-PUBLIC-DOMAIN.txt','sqlite3/sqlite3.h',10)
            if p['name']=='zstd-sys' and 'zstd/lib/common/xxhash.c' in members:excerpt('zstd/lib/common/XXHASH-SOURCE-NOTICE.txt','zstd/lib/common/xxhash.c',9)
            need(picks,f'{tag}: no retained license/notice; inspect upstream before releasing')
            for rel,b in picks.items():expected[f'{tag}/{rel}']=b
            if 'MPL' in raw:mpl[cf.name]=cf
            meta.append(dict(name=p['name'],version=p['version'],declared=raw,sha256=p['checksum'],notice_files=len(picks)))
    return expected,meta,mpl
def write_inventory(ver,meta):
    rows=['# Third-party software','',f'Locked dependencies for FolioDelta {ver}. This is a **source inventory**, not a list of objects in every executable. Packages may be host tools, target-specific or unused by a given build. The declarations below are intentionally preserved as written by the authors. See [dependency and runtime notes](../docs/DEPENDENCIES.md) for license-file declarations, native components, applicable exceptions, and the checks performed.','',f'{len(meta)} crates.io packages, plus one [local library-only reader](../vendor/zim-reader/PROVENANCE.md) listed separately; the local reader’s unmodified MIT/Apache notices accompany source and binary packages. Exact upstream MPL source archives are supplied in [mpl-sources/](mpl-sources/). Notices are under [licenses/](licenses/); toolchain notices also accompany this repository.','','| Package | Declared license or file | Exact source archive |','|---|---|---|']
    for m in meta:
        tag=m['name']+'-'+m['version'];rows.append(f"| {tag} | {m['declared']} | [source](https://static.crates.io/crates/{m['name']}/{tag}.crate) |")
    return ('\n'.join(rows)+'\n').encode()
def base_manifest():
    return ''.join(f'{filehash(p)}  {r}\n' for r,p in sorted(files(THIRD).items()) if r!=MANIFEST)
def verify_archives(ps):
    metadata=json.loads((THIRD/'locked-components.json').read_text());need(isinstance(metadata,list),'invalid component inventory')
    seen=set()
    for m in metadata:
        tag=m['name']+'-'+m['version']
        need(tag not in seen and tag in ps and m['sha256']==ps[tag]['checksum'],f'{tag}: lock inventory mismatch')
        seen.add(tag);need(len(files(THIRD/'licenses'/tag))==m['notice_files'],f'{tag}: missing notices')
    need(seen==set(ps),'inventory missing locked packages')
    need({f.name for f in (THIRD/'licenses').iterdir() if f.is_dir()}==seen,'stale/unreviewed notice directories')
    need((THIRD/'README.md').read_bytes()==write_inventory(lock()[0],metadata),'README inventory drift')
    mpl_expected={m['name']+'-'+m['version']+'.crate': m['sha256'] for m in metadata if 'MPL' in m['declared']}
    need({n:filehash(p) for n,p in files(THIRD/'mpl-sources').items()}==mpl_expected,'MPL source archive differs or missing')
    need((THIRD/MANIFEST).read_bytes()==base_manifest().encode(),'notice tree changed; regenerate/review manifest')
    return len(metadata),sum(m['notice_files'] for m in metadata),len(mpl_expected)
def verify_zip(path):
    with zipfile.ZipFile(path) as z:
        names=z.namelist();roots={n.split('/',1)[0] for n in names}
        need(len(roots)==1 and len(names)==len(set(names)),f'{path.name}: ambiguous release root or duplicate paths')
        prefix=roots.pop()+'/THIRD-PARTY/'
        actual={n[len(prefix):] for n in names if n.startswith(prefix) and not n.endswith('/')}
        expected=files(THIRD);need(actual==set(expected),f'{path.name}: notices missing or stale')
        for r,p in expected.items():need(digest(z.read(prefix+r))==filehash(p),f'{path.name}: notice mismatch {r}')
def main():
    cli=argparse.ArgumentParser(description=__doc__)
    cli.add_argument('--registry-cache',type=Path,help='Cargo registry/cache or its crates.io index subdirectory')
    cli.add_argument('--refresh',action='store_true',help='Replace only generated notice inventories and their checksums, after a successful offline source check')
    cli.add_argument('--zip',action='append',type=Path,default=[],help='Require exact THIRD-PARTY tree in this release ZIP')
    cli.add_argument('--vendor-crate',type=Path,help='Optionally compare all 13 unchanged vendored files to the exact published zim-0.5.0.crate (independently pinned digest)')
    a=cli.parse_args(); ver,ps=lock(); verify_vendor(a.vendor_crate)
    if a.registry_cache or a.refresh:
        cache=a.registry_cache or Path(os.environ.get('CARGO_HOME',str(Path.home()/'.cargo')))/'registry/cache'
        expected,meta,mpl=source_inventory(cache,ps)
        if a.refresh:
            # Only replace known generated folders after preparing their COMPLETE successors.
            with tempfile.TemporaryDirectory(prefix='folio-notices-',dir=ROOT) as n:
                staging=Path(n)
                for sub in ('licenses','mpl-sources'):(staging/sub).mkdir()
                for name,b in expected.items():
                    dest=staging/'licenses'/name;dest.parent.mkdir(parents=True,exist_ok=True);dest.write_bytes(b)
                for name,cf in mpl.items():shutil.copyfile(cf,staging/'mpl-sources'/name)
                for sub in ('licenses','mpl-sources'):
                    dst=THIRD/sub
                    if dst.exists():dst.rename(staging/('previous-'+sub))
                    (staging/sub).rename(dst)
                (THIRD/'locked-components.json').write_bytes((json.dumps(meta,indent=2,ensure_ascii=False)+'\n').encode())
                (THIRD/'README.md').write_bytes(write_inventory(ver,meta))
                (THIRD/MANIFEST).write_bytes(base_manifest().encode())
        else:
            actual=files(THIRD/'licenses')
            need(actual.keys()==expected.keys(),'retained notice paths differ from locked source')
            for n,p in actual.items():need(p.read_bytes()==expected[n],f'notice differs from source: {n}')
            need(json.loads((THIRD/'locked-components.json').read_text())==meta,'license declaration/source inventory drift')
        print(f'{len(ps)} registry archive SHA-256 values match Cargo.lock; {len(expected)} upstream/supplemental notice files checked.')
    n,notices,mpl=verify_archives(ps)
    print(f'FolioDelta {ver}: {n} registry crates + 1 vendored reader (13 byte-checked upstream files); {notices} retained crate notices; {mpl} matching MPL source archives. Inventory matches.')
    for p in a.zip:verify_zip(p);print(f'{p.name}: third-party tree matches.')
if __name__=='__main__':
    try:main()
    except (OSError,ValueError,KeyError,tarfile.TarError,zipfile.BadZipFile) as e:sys.exit('Audit failed: '+str(e))
