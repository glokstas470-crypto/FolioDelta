#!/usr/bin/env python3
"""Read an actual 0.2.0 state/index with 0.2.1 and apply a real pre-existing patch.
No network. Usage: python tests/e2e_021_upgrade.py PATH_TO_0.2.0 PATH_TO_0.2.1
"""
import argparse, hashlib, pathlib, subprocess, tempfile
ROOT=pathlib.Path(__file__).resolve().parents[1]
def run(binary,*args):
    return subprocess.run([str(binary),*map(str,args)],capture_output=True,check=True,timeout=90).stdout
def paths(binary,state,query):
    return {line.split('\t')[0] for line in run(binary,'search',state,query).decode().splitlines()}
def check(old,new):
    assert run(old,'--version').decode().strip()=='foliodelta 0.2.0'
    assert run(new,'--version').decode().strip()=='foliodelta 0.2.1'
    with tempfile.TemporaryDirectory(prefix='fd-021-compat-') as td:
        root=pathlib.Path(td);state=root/'reader state'; z=ROOT/'fixtures'/'base.zim'
        base_hash=hashlib.sha256(z.read_bytes()).hexdigest()
        run(old,'init',z,state)
        p1=ROOT/'demo'/'edition-1.fdp';h1=hashlib.sha256(p1.read_bytes()).hexdigest()
        run(old,'apply',state,p1,h1);run(old,'index',state)
        for q in ['08:30','Reed','озера','bridge']:
            assert paths(old,state,q)==paths(new,state,q),q
        assert paths(new,state,'08:30')=={'guides/shore.html'}
        assert b'08:30' in run(new,'read',state,'guides/shore.html')
        p2=ROOT/'demo'/'edition-2.fdp';h2=hashlib.sha256(p2.read_bytes()).hexdigest()
        run(new,'apply',state,p2,h2)
        assert paths(new,state,'09:00')=={'guides/shore.html'}
        assert not paths(new,state,'08:30')
        run(new,'index',state)
        assert paths(new,state,'09:00')=={'guides/shore.html'}
        assert b'09:00' in run(new,'read',state,'guides/shore.html')
        assert hashlib.sha256(z.read_bytes()).hexdigest()==base_hash
        print('PASS: 0.2.0 updated state and pre-existing full-text index opened by 0.2.1; old patch applied, stale results gone, index rebuilt, original ZIM unchanged.')
if __name__=='__main__':
    ap=argparse.ArgumentParser(description=__doc__);ap.add_argument('old',type=pathlib.Path);ap.add_argument('new',type=pathlib.Path)
    a=ap.parse_args();check(a.old.resolve(strict=True),a.new.resolve(strict=True))
