#!/usr/bin/env python3
"""Offline, non-destructive Linux benchmark; JSON to stdout. No dependencies.
Example: python scripts/bench_updates.py ./target/release/foliodelta fixtures/*.zim
Optionally include independent upstream tools with --zim-tools /dir/containing/zimdiff.
The sampler reports observed maxima, not a hard disk-space or speed guarantee.
"""
import argparse, hashlib, json, os, pathlib, platform, subprocess, sys, tempfile, time

def usage(root):
    files=[]
    for p in root.rglob('*'):
        try:
            if p.is_file(): files.append(p.stat())
        except FileNotFoundError: pass  # short-lived SQLite journals
    return sum(s.st_size for s in files),sum(s.st_blocks*512 for s in files)

def invoke(args, monitor=None):
    start=time.monotonic(); observed=[0,0]; sample_count=0
    def sample():
        nonlocal sample_count
        if monitor:
            for i,v in enumerate(usage(monitor)): observed[i]=max(observed[i],v)
            sample_count+=1
    sample()
    with tempfile.TemporaryFile() as stdout,tempfile.TemporaryFile() as stderr:
        proc=subprocess.Popen(list(map(str,args)),stdout=stdout,stderr=stderr)
        while True:
            sample()
            pid,status,ru=os.wait4(proc.pid,os.WNOHANG)
            if pid:
                proc.returncode=os.waitstatus_to_exitcode(status); break
            time.sleep(.001)
        sample(); stdout.seek(0); stderr.seek(0)
        if proc.returncode: raise RuntimeError(f'{args[0]} failed ({proc.returncode}): {(stderr.read() or stdout.read())[-1200:]!r}')
        out=stdout.read()
    return out,{'elapsed_seconds':round(time.monotonic()-start,5),'wait4_ru_maxrss_KiB':ru.ru_maxrss,
                'sampled_max_apparent_bytes':observed[0],'sampled_max_allocated_bytes':observed[1],'samples':sample_count}
def bytehash(p):
    with p.open('rb') as f: return hashlib.file_digest(f,'sha256').hexdigest() if hasattr(hashlib,'file_digest') else hashlib.sha256(f.read()).hexdigest()
def bench(binary,zims,up):
    print(json.dumps({'os':platform.platform(),'binary':str(binary),'editions':[{'name':p.name,'bytes':p.stat().st_size,'sha256':bytehash(p)} for p in zims]}),flush=True)
    with tempfile.TemporaryDirectory(prefix='folio-bench-') as root:
        d=pathlib.Path(root); state=d/'state'; pub=d/'publish'; pub.mkdir()
        _,run=invoke([binary,'init',zims[0],state],state)
        print(json.dumps({'init':run,'state_apparent_bytes':usage(state)[0]}),flush=True)
        for n,(old,new) in enumerate(zip(zims,zims[1:]),1):
            # The simulated client already has base/state. The publisher holds both editions.
            patch=pub/f'{n}.fd'; digest,pr=invoke([binary,'publish',old,new,patch])
            h=digest.decode().strip(); assert h==bytehash(patch)
            size=patch.stat().st_size; initial=usage(state)[0]
            _,ap=invoke([binary,'apply',state,patch,h],state)
            final,allocated=usage(state)
            row={'transition':n,'wire_patch_bytes':size,'new_archive_bytes':new.stat().st_size,
                 'wire_as_percent_of_full':round(100*size/new.stat().st_size,2),'publish':pr,'apply_state_only':ap,
                 'state_before_bytes':initial,'state_after_bytes':final,'state_after_allocated_bytes':allocated,
                 'patch_plus_sampled_peak_state_bytes':size+ap['sampled_max_apparent_bytes'],
                 'peak_extra_vs_previous_state_including_patch_bytes':size+ap['sampled_max_apparent_bytes']-initial}
            if up:
                u=d/f'upstream-{n}'; u.mkdir(); diff=u/'update.zim'; out=u/'rebuilt.zim'
                try:
                    _,a=invoke([up/'zimdiff',old,new,diff])
                    msg,b=invoke([up/'zimpatch',old,diff,out],u)
                    if not out.is_file():
                        note=msg.decode(errors='replace').split('[ERROR]:')[-1].strip()
                        raise RuntimeError('zimpatch produced no output: '+note[-280:])
                    row['upstream']={'wire_bytes':diff.stat().st_size,'rebuilt_file_bytes':out.stat().st_size,
                                     'rebuilt_byte_identical_to_target':bytehash(out)==bytehash(new),
                                     'publish':a,'patch_diff_and_output_sampled':b}
                except RuntimeError as exc: row['upstream']={'error':str(exc), 'partial_diff_bytes':diff.stat().st_size if diff.exists() else None}
            print(json.dumps(row),flush=True)
if __name__=='__main__':
    if not sys.platform.startswith('linux'): raise SystemExit('This measurement script expects Linux wait4/st_blocks semantics.')
    p=argparse.ArgumentParser(description=__doc__);p.add_argument('binary',type=pathlib.Path)
    p.add_argument('zims',type=pathlib.Path,nargs='+');p.add_argument('--zim-tools',type=pathlib.Path)
    args=p.parse_args()
    if len(args.zims)<2: p.error('need at least two editions in chronological order')
    bench(args.binary.resolve(strict=True),[z.resolve(strict=True) for z in args.zims],args.zim_tools.resolve(strict=True) if args.zim_tools else None)
