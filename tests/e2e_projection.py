#!/usr/bin/env python3
"""Independent libzim oracle; exact reader-visible content through the shipped CLI.

Usage: python tests/e2e_projection.py /path/to/foliodelta A.zim B.zim [C.zim ...]
Install the verification-only dependency: python -m pip install libzim==4.1.0
No downloads are performed; supplied archives are never modified. Run small sets only:
each individual CLI read intentionally re-opens the immutable base.
"""
import argparse, hashlib, pathlib, subprocess, sys, tempfile, struct
from libzim.reader import Archive

def digest(p):
    h = hashlib.sha256()
    with p.open('rb') as f:
        for block in iter(lambda: f.read(1024 * 1024), b''):
            h.update(block)
    return h.hexdigest()

def cli(binary, *args, success=True):
    result = subprocess.run([str(binary), *map(str, args)], capture_output=True, timeout=120)
    if (result.returncode == 0) != success:
        raise AssertionError(f"{list(args)!r}: code {result.returncode}; {result.stderr.decode(errors='replace')[:500]}")
    return result.stdout

def project(binary, state, snapshot, projector=None):
    archive = Archive(snapshot)
    assert archive.check(), f'upstream check failed for {snapshot}'
    entries = {e.path: e for e in archive.iter_by_path()}
    assert len(entries) == archive.entry_count
    def display(s):
        return ''.join(' ' if ord(c) < 32 or 127 <= ord(c) <= 159 else c for c in s)
    listing = cli(binary, 'list', state).decode().splitlines()
    want = [display(p)+'\t'+display(e.title if e.title.strip() else p) for p,e in sorted(entries.items())]
    assert listing == want, ('listing differs', sorted(set(want)-set(listing))[:4], sorted(set(listing)-set(want))[:4])
    count_bytes=0
    redirects=0
    h=hashlib.sha256()
    def field(b):
        if isinstance(b,str): b=b.encode()
        h.update(struct.pack('<Q',len(b))); h.update(b)
    step=max(1,len(entries)//48)
    for i,(path, entry) in enumerate(entries.items()):
        item = entry
        for _ in range(64):
            if not item.is_redirect: break
            item = item.get_redirect_entry()
        else: raise ValueError('oracle only accepts resolved redirects: '+path)
        wanted=bytes(item.get_item().content)
        field(path);field(entry.title if entry.title else path)
        if entry.is_redirect:field(b'R');field(entry.get_redirect_entry().path)
        else:field(b'I');field(entry.get_item().mimetype)
        field(wanted)
        if not projector or i%step==0:
            actual=cli(binary,'read',state,path)
            assert wanted == actual, f'content differs for {path!r} ({len(wanted)} vs {len(actual)} bytes)'
        redirects+=int(entry.is_redirect)
        count_bytes+=len(wanted)
    if projector:
        got=cli(projector,state).decode().strip()
        assert got==f'{len(entries)} {count_bytes} {h.hexdigest()}', ('reader/oracle projection mismatch',got,h.hexdigest())
        print(f'  Full metadata/content digest: {h.hexdigest()}; public CLI raw reads: {(len(entries)+step-1)//step}.',flush=True)
    print(f'{snapshot.name}: {len(entries)} paths, {redirects} redirects, {count_bytes} resolved bytes match upstream',flush=True)
    return set(entries)

def verify(binary, snapshots, projector=None):
    before=[digest(z) for z in snapshots]
    with tempfile.TemporaryDirectory(prefix='foliodelta-e2e-') as name:
        tmp=pathlib.Path(name); state=tmp/'state'
        cli(binary,'init',snapshots[0],state)
        cli(binary,'init',snapshots[0],state,success=False)
        current = project(binary,state,snapshots[0],projector)
        cli(binary,'read',state,'__foliodelta_qa_missing_path__',success=False)
        cli(binary,'search',state,' ',success=False)
        patches=[]
        for i,(old,new) in enumerate(zip(snapshots,snapshots[1:])):
            p=tmp/f'{i}.fd'; got=cli(binary,'publish',old,new,p).decode().strip()
            assert got==digest(p)
            cli(binary,'publish',old,new,p,success=False)
            assert digest(p)==got
            patches.append((p,got))
        if len(patches)>1:
            cli(binary,'apply',state,*patches[1],success=False)
        for i,(p,h) in enumerate(patches):
            listing=cli(binary,'list',state)
            cli(binary,'apply',state,p,'not-a-digest',success=False)
            cli(binary,'apply',state,p,'0'*64,success=False)
            # Incomplete transfer: use independent hash of the truncated bytes, to
            # exercise transaction rollback rather than only the digest check.
            short=tmp/f'short{i}.fd'; short.write_bytes(p.read_bytes()[:-1])
            cli(binary,'apply',state,short,digest(short),success=False)
            assert cli(binary,'list',state)==listing
            cli(binary,'apply',state,p,h)
            cli(binary,'apply',state,p,h,success=False)
            seen=project(binary,state,snapshots[i+1],projector)
            gone=sorted(current-seen)
            for key in (gone[:16] if projector else gone): cli(binary,'read',state,key,success=False)
            current=seen
            print(f'update {i+1}: {p.stat().st_size} patch bytes / {snapshots[i+1].stat().st_size} new ZIM bytes',flush=True)
        assert before == [digest(z) for z in snapshots], 'an input file was modified'
        print('PASS: CLI projection, immutable inputs, wrong digest, incomplete update, duplicate/reordered application and missing paths (where applicable).')

if __name__=='__main__':
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument('binary',type=pathlib.Path); parser.add_argument('snapshots',nargs='+',type=pathlib.Path)
    parser.add_argument('--projector',type=pathlib.Path,help='Optional compiled QA reader: full path/title/kind/MIME/direct-target/resolved-body hash plus ~48 public CLI reads instead of all processes.')
    args=parser.parse_args()
    verify(args.binary.resolve(strict=True),[p.resolve(strict=True) for p in args.snapshots],args.projector.resolve(strict=True) if args.projector else None)
