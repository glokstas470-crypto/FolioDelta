#!/usr/bin/env python3
"""Time the same complete search through a persistent localhost reader.
Run separately with 0.1 (no --index) and 0.2 (--index), on the same ZIM.
No imported Python packages. Linux only. Writes only inside a temporary directory.
"""
import argparse, hashlib, json, math, pathlib, statistics, tempfile, time, urllib.parse, urllib.request
import contextlib, subprocess
from html.parser import HTMLParser
from bench_updates import invoke, usage

class Page(HTMLParser):
    def __init__(self): super().__init__();self.results=[];self.cursors=[]
    def handle_starttag(self,tag,attrs):
        if tag!='a': return
        href=dict(attrs).get('href',''); parts=urllib.parse.urlsplit(href); q=urllib.parse.parse_qs(parts.query)
        if parts.path=='/article' and 'p' in q:
            self.results.append(q['p'][0])
        if parts.path=='/search' and 'cursor' in q:
            self.cursors.append((int(q['cursor'][0]),href))

@contextlib.contextmanager
def server(binary,state):
    t=time.monotonic();proc=subprocess.Popen([binary,'serve',str(state),'0'],stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True)
    try:
        url=proc.stdout.readline().strip()
        assert urllib.parse.urlsplit(url).hostname=='127.0.0.1',(url,proc.stderr.readline())
        yield url,time.monotonic()-t
    finally:
        proc.terminate()
        try:proc.wait(4)
        except subprocess.TimeoutExpired:proc.kill();proc.wait()

def search(op,url,q):
    last=0;path='/search?'+urllib.parse.urlencode({'q':q});found=[];pages=0; t=time.monotonic();first=0
    while True:
        with op.open(urllib.parse.urljoin(url,path),timeout=60) as resp: b=resp.read()
        if pages==0:first=time.monotonic()-t
        p=Page();p.feed(b.decode());found.extend(p.results);pages+=1
        forwards=[(n,h) for n,h in p.cursors if n>last]
        if not forwards:break
        last,path=min(forwards)
        if pages>10_000:raise RuntimeError('pagination did not terminate')
    assert len(set(found))==len(found),'duplicate path across pages'
    return {'first_page_ms':1000*first,'all_pages_ms':1000*(time.monotonic()-t),'paths':sorted(found),'pages':pages}

if __name__=='__main__':
    p=argparse.ArgumentParser(description=__doc__);p.add_argument('binary',type=pathlib.Path);p.add_argument('zim',type=pathlib.Path)
    p.add_argument('queries',nargs='+');p.add_argument('--index',action='store_true');p.add_argument('--repeats',type=int,default=7)
    a=p.parse_args();binary=a.binary.resolve(strict=True);zim=a.zim.resolve(strict=True);assert a.repeats>=1
    op=urllib.request.build_opener(urllib.request.ProxyHandler({}))
    with tempfile.TemporaryDirectory(prefix='fd-search-') as tmp:
        state=pathlib.Path(tmp)/'state';invoke([binary,'init',zim,state]); initial=usage(state)[0]
        if a.index:
            output,measure=invoke([binary,'index',state],state)
            print(json.dumps({'build':measure,'on_disk_increment_bytes':usage(state)[0]-initial,'status':invoke([binary,'status',state])[0].decode()}),flush=True)
        with server(binary,state) as (url,start):
            print(json.dumps({'warm_server_start_s':start,'queries':a.queries,'zip_bytes':zim.stat().st_size,'indexed':a.index}),flush=True)
            for q in a.queries:
                reference=search(op,url,q)  # warm each exact search for both engines
                first=[];allpages=[]
                for i in range(a.repeats):
                    run=search(op,url,q);assert run['paths']==reference['paths'];first.append(run['first_page_ms']);allpages.append(run['all_pages_ms'])
                print(json.dumps({'query':q,'count':len(reference['paths']),'path_set_sha256':hashlib.sha256('\0'.join(reference['paths']).encode()).hexdigest(),
                  'http_pages':reference['pages'],'cold_query_ms':round(reference['all_pages_ms'],3),'first_page_median_ms':round(statistics.median(first),3),
                  'all_pages_median_ms':round(statistics.median(allpages),3),'n':len(allpages),'all_pages_p95_ms':round(sorted(allpages)[math.ceil(.95*len(allpages))-1],3),'first_page_p95_ms':round(sorted(first)[math.ceil(.95*len(first))-1],3),'all_pages_samples_ms':[round(x,3)for x in allpages]},ensure_ascii=False),flush=True)
