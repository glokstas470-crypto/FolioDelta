// Test-only, read-only auditor. No product command/API added.
#![allow(dead_code)]
#[path="../../src/archive.rs"] mod archive;
#[path="../../src/core.rs"] mod core;
#[path="../../src/offers.rs"] mod offers;
use anyhow::Result;
use sha2::{Digest,Sha256};
fn part(h:&mut Sha256,b:&[u8]) { h.update((b.len() as u64).to_le_bytes());h.update(b); }
fn main()->Result<()> {
    let path=std::env::args_os().nth(1).expect("STATE");let r=core::Reader::open(std::path::Path::new(&path))?;
    let mut hash=Sha256::new();let mut n=0;let mut bytes=0;
    for e in r.entries()? {
        part(&mut hash,e.path.as_bytes());part(&mut hash,e.title.as_bytes());
        match e.kind {
            archive::Kind::Item(mime)=>{part(&mut hash,b"I");part(&mut hash,mime.as_bytes());}
            archive::Kind::Redirect(target)=>{part(&mut hash,b"R");part(&mut hash,target.as_bytes());}
        }
        let body=r.read(&e.path)?;part(&mut hash,&body);n+=1;bytes+=body.len();
    }
    println!("{} {} {:x}",n,bytes,hash.finalize());Ok(())
}
