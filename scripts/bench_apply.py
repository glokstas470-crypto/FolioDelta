#!/usr/bin/env python3
"""Compare two release binaries applying an identical already-published patch, interleaved.
Linux only. Both must support that patch format. No downloading or persisted state.
"""
import argparse, hashlib, json, pathlib, tempfile
from bench_updates import invoke,usage
p=argparse.ArgumentParser(description=__doc__)
p.add_argument('archive',type=pathlib.Path);p.add_argument('patch',type=pathlib.Path);p.add_argument('trusted_sha256');p.add_argument('binaries',nargs='+',type=pathlib.Path);p.add_argument('--rounds',type=int,default=3)
a=p.parse_args();archive=a.archive.resolve(strict=True);patch=a.patch.resolve(strict=True);bins=[b.resolve(strict=True) for b in a.binaries]
assert a.rounds>0 and hashlib.sha256(patch.read_bytes()).hexdigest()==a.trusted_sha256
with tempfile.TemporaryDirectory(prefix='fd-apply-') as td:
    d=pathlib.Path(td)
    for n in range(a.rounds):
        for j,b in enumerate(bins if n%2==0 else reversed(bins)):
            state=d/f'{n}-{j}'
            invoke([b,'init',archive,state]); initial=usage(state)[0]
            _,stats=invoke([b,'apply',state,patch,a.trusted_sha256],state)
            print(json.dumps({'round':n+1,'binary':str(b),'apply':stats,'overlay_after_bytes':usage(state)[0],
              'peak_extra_including_input_patch':stats['sampled_max_apparent_bytes']+patch.stat().st_size-initial}),flush=True)
