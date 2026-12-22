#!/usr/bin/env python3
"""Offline upgrade test using an independently retained 0.1 binary and its patches."""
import argparse, pathlib, tempfile
from e2e_projection import cli,project,digest
from e2e_reader import serve,get
ROOT=pathlib.Path(__file__).resolve().parents[1]

def status(b,s):
    return dict(x.split('=',1) for x in cli(b,'status',s).decode().splitlines() if '=' in x)
def paths(b,s,q):
    return {line.split('\t')[0] for line in cli(b,'search',s,q).decode().splitlines()}
def check(old,new,z):
    with tempfile.TemporaryDirectory(prefix='fd-upgrade-') as td:
        d=pathlib.Path(td);s=d/'s';p01=d/'old.fdp';p12=d/'new.fdp'
        cli(old,'init',z[0],s); sha=cli(old,'publish',z[0],z[1],p01).decode().strip()
        assert p01.read_bytes()[:8]==b'FOLIOD02' and sha==digest(p01)
        assert paths(old,s,'Base survey')==paths(new,s,'Base survey')=={'index.html'}
        # Existing 0.1 library, not a reinitialized state. Build search without altering it.
        assert status(new,s).get('search_index')=='missing',status(new,s)
        cli(new,'index',s); assert status(new,s).get('search_index')=='ready',status(new,s)
        cli(new,'apply',s,p01,sha)
        assert status(new,s).get('search_index')=='stale',status(new,s)
        assert 'index.html' not in paths(new,s,'Base survey') and 'index.html' in paths(new,s,'Summer revision')
        with serve(new,s) as url:
            code,_,body=get(url,'search?q=Summer%20revision')
            assert code==200 and b'data-search-mode="scan"' in body and b'index.html' in body
        project(new,s,z[1])
        cli(new,'index',s); assert status(new,s).get('search_index')=='ready',status(new,s)
        assert 'index.html' not in paths(new,s,'Base survey') and 'index.html' in paths(new,s,'Summer revision')
        with serve(new,s) as url:
            code,_,body=get(url,'search?q=Summer%20revision')
            assert code==200 and b'data-search-mode="indexed"' in body and b'index.html' in body
        h=cli(new,'publish',z[1],z[2],p12).decode().strip()
        cli(new,'apply',s,p12,h)
        assert 'index.html' in paths(new,s,'Autumn revision') and 'index.html' not in paths(new,s,'Summer revision')
        project(new,s,z[2])
        # Upgrade an ALREADY patched 0.1 state, not only a freshly initialized one.
        s2=d/'existing-01';cli(old,'init',z[0],s2);cli(old,'apply',s2,p01,sha);project(new,s2,z[1])
        cli(new,'apply',s2,p12,h);project(new,s2,z[2])
        print('PASS: existing 0.1 state, legacy patch, 0.1-patched state and new-format chain; indexed/stale/fresh search.')
if __name__=='__main__':
    p=argparse.ArgumentParser(description=__doc__);p.add_argument('old',type=pathlib.Path);p.add_argument('new',type=pathlib.Path);a=p.parse_args()
    check(a.old.resolve(strict=True),a.new.resolve(strict=True),[ROOT/'fixtures'/s for s in ('base.zim','update-1.zim','update-2.zim')])
