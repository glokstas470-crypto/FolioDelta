#!/usr/bin/env python3
"""Linux: cancel an actual index rebuild after a WAL write; old committed results must remain usable.
Pass a multi-MB ordinary ZIM so the observer can see the write before commit.
"""
from pathlib import Path
import argparse, subprocess, tempfile, time
from e2e_projection import cli

if __name__=='__main__':
    p=argparse.ArgumentParser(description=__doc__);p.add_argument('binary',type=Path);p.add_argument('zim',type=Path);p.add_argument('query');a=p.parse_args()
    b=a.binary.resolve(strict=True)
    with tempfile.TemporaryDirectory(prefix='fd-cancel-index-') as d:
        s=Path(d)/'state';cli(b,'init',a.zim.resolve(strict=True),s);cli(b,'index',s)
        old=cli(b,'search',s,a.query);assert old.strip()
        proc=subprocess.Popen([b,'index',s,'--rebuild'],stdout=subprocess.PIPE,stderr=subprocess.PIPE)
        try:
            until=time.monotonic()+45
            while proc.poll() is None and time.monotonic()<until:
                journals=list(s.glob('reader-search*-wal'))
                if any(f.exists() and f.stat().st_size>=65536 for f in journals):break
                time.sleep(.001)
            else:raise RuntimeError('rebuild completed before an active WAL could be observed, or exceeded the time bound')
            proc.terminate();proc.wait(5)
            assert proc.returncode!=0
        finally:
            if proc.poll() is None:proc.kill();proc.wait()
        assert b'search_index=ready' in cli(b,'status',s)
        assert cli(b,'search',s,a.query)==old
        print('PASS: cancelled rebuild after a 64 KiB+ WAL write; previous indexed results survived.')
