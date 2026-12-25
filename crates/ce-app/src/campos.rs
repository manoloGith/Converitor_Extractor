use crate::app::App; use crate::lienzo::Hecho; use crate::Marco; use ce_modelo::Rect;
impl App {
 pub fn nuevo_documento_campos(&mut self){} pub fn reconocido_para_campos(&mut self){} pub fn borrar_plantilla(&mut self){}
 pub fn borrar_campo_elegido(&mut self){} pub fn marcos_campos(&self)->Vec<Marco>{vec![]} pub fn cajas_campos(&self)->Vec<(String,Rect)>{vec![]}
 pub fn id_campo_elegido(&self)->Option<String>{None} pub fn gesto_en_campos(&mut self,_:Hecho){}
}
