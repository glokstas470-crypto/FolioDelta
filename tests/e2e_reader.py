#!/usr/bin/env python3
"""Small, offline test of the human entry points: search, localhost reader, and updates."""
import argparse, contextlib, pathlib, subprocess, tempfile, urllib.error, urllib.parse, urllib.request
from html.parser import HTMLParser
ROOT=pathlib.Path(__file__).resolve().parents[1]

def run(binary,*args,ok=True):
    p=subprocess.run([binary,*map(str,args)],capture_output=True,timeout=45)
    assert (p.returncode==0)==ok,(args,p.returncode,p.stderr.decode(errors='replace')[:400])
    return p.stdout

@contextlib.contextmanager
def serve(binary,state):
    p=subprocess.Popen([binary,'serve',str(state),'0'],stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True)
    try:
        url=p.stdout.readline().strip()
        parts=urllib.parse.urlsplit(url)
        assert parts.scheme=='http' and parts.hostname=='127.0.0.1' and parts.port
        yield url
    finally:
        p.terminate()
        try:p.wait(4)
        except subprocess.TimeoutExpired:p.kill();p.wait()

def get(base,path):
    opener=urllib.request.build_opener(urllib.request.ProxyHandler({}))
    try:
        with opener.open(base+path,timeout=10) as response:
            return response.status,response.headers,response.read()
    except urllib.error.HTTPError as exc: return exc.code,exc.headers,exc.read()

class Page(HTMLParser):
    def __init__(self): super().__init__();self.refs=[]
    def handle_starttag(self,tag,attrs):
        attrs=dict(attrs)
        if tag in ('img','link','source','script') and ('src' in attrs or 'href' in attrs):
            self.refs.append(attrs.get('src',attrs.get('href')))

def inspect(binary,state,stage):
    words=['Base survey','Summer revision','Autumn revision']
    for i,w in enumerate(words):
        output=run(binary,'search',state,w).decode().splitlines()
        assert any(l.split('\t')[0]=='index.html' for l in output)==(i==stage),(stage,w,output)
    with serve(binary,state) as url:
        status,h,b=get(url,''); assert status==200 and 'FolioDelta' in b.decode()
        status,h,b=get(url,'article?p=index.html'); assert status==200 and words[stage] in b.decode()
        page=Page();page.feed(b.decode());assert all(urllib.parse.urlsplit(ref).netloc=='' for ref in page.refs)
        status,h,b=get(url,'asset?p=assets%2Fmap.png');assert status==200 and h.get_content_type()=='image/png' and b==run(binary,'read',state,'assets/map.png')
        status,h,b=get(url,'article?p='+urllib.parse.quote('guides/озеро.html',safe=''));assert status==200
        status,h,b=get(url,'search?q='+urllib.parse.quote(words[stage])); assert status==200 and 'index.html' in b.decode()
        status,h,b=get(url,'article?p=foliodelta-missing'); assert status==404

if __name__=='__main__':
    ap=argparse.ArgumentParser(description=__doc__);ap.add_argument('binary',type=pathlib.Path)
    args=ap.parse_args();binary=args.binary.resolve(strict=True);zs=[ROOT/'fixtures'/f for f in ('base.zim','update-1.zim','update-2.zim')]
    with tempfile.TemporaryDirectory(prefix='fd-reader-') as d:
        d=pathlib.Path(d);state=d/'state'
        run(binary,'init',zs[0],state)
        for i,z in enumerate(zs):
            if i:
                p=d/f'p{i}';sha=run(binary,'publish',zs[i-1],z,p).decode().strip();run(binary,'apply',state,p,sha)
            inspect(binary,state,i)
    print('PASS: all three editions searched offline, localhost HTTP home/article/UTF-8 path/image/404/search and no external HTML subresources on exemplar.')
    from e2e_titles import check as check_titles
    check_titles()
