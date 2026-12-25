// Genera los PDF digitales de prueba a partir de pruebas/fuentes/*.html.
// Uso: node pruebas/generar_digitales.js   (necesita Playwright con Chromium)
const { chromium } = require('playwright');
const fs = require('fs'), path = require('path');
(async () => {
  const b = await chromium.launch(), p = await b.newPage();
  const dir = path.join(__dirname, 'fuentes');
  for (const f of fs.readdirSync(dir).filter(f => f.endsWith('.html'))) {
    await p.goto('file://' + path.join(dir, f));
    const n = f.replace('.html', '');
    const cab = n === 'contrato' ? 'Contrato de arrendamiento' : n === 'articulo' ? 'Revista de Ecología Aplicada, vol. 12' : '';
    const est = 'font:8pt Liberation Sans;width:100%;text-align:center';
    await p.pdf({ path: path.join(__dirname, 'pdf', n + '.pdf'), format: 'A4', printBackground: true,
      margin: { top: '24mm', bottom: '22mm', left: '20mm', right: '20mm' }, displayHeaderFooter: !!cab,
      headerTemplate: `<div style="${est}">${cab}</div>`,
      footerTemplate: `<div style="${est}">Página <span class="pageNumber"></span> de <span class="totalPages"></span></div>` });
  }
  await b.close();
})();
