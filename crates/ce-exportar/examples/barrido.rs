use lopdf::*;
fn main(){ for f in std::env::args().skip(1){ let Ok(d)=std::fs::read(&f) else {continue}; match Document::load_mem(&d){ Err(e)=>println!("{f} ERROR {e}"), Ok(p)=>{
 let mut n=0; for o in p.objects.values(){ v(&p,o,&mut n);} if n>0||p.is_encrypted()||p.was_encrypted(){println!("{f} faltan {n} cif {} {}",p.is_encrypted(),p.was_encrypted());}}}}}
fn v(p:&Document,o:&Object,n:&mut usize){match o{Object::Reference(i)=>{if !p.objects.contains_key(i)&&matches!(p.reference_table.get(i.0),Some(xref::XrefEntry::Normal{..}|xref::XrefEntry::Compressed{..})){*n+=1}},Object::Array(a)=>a.iter().for_each(|o|v(p,o,n)),Object::Dictionary(d)=>d.iter().for_each(|(_,o)|v(p,o,n)),Object::Stream(s)=>s.dict.iter().for_each(|(_,o)|v(p,o,n)),_=>{}}}
