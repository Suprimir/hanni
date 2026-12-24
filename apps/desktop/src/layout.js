// Runs only in Qt's isolated application world. Book scripts stay disabled.
// Anchors are offsets in the original body text, independent of wrapping. From PICTURE on they
// number the pictures instead, for screens without text. `shift` is how far the top of the
// screen is past the top of the anchor, in thousandths of its height; 0 means unknown.
// In continuous reading (`flow`) other documents may show above and below this one. Then `pos`
// can be past either end, and flow.rs puts the pieces together.
(q => {
  const root = document.documentElement, body = document.body;
  const w = innerWidth, h = innerHeight;
  // The page learns its new size after the view. Measuring before that keeps the
  // margins and columns of the old one.
  if(q.w && !q.settled && (w!==q.w || h!==q.h)) return {resizing:true};
  const nodes = [];
  let length = 0;
  const walker = document.createTreeWalker(body,NodeFilter.SHOW_TEXT);
  while (walker.nextNode()) {
    const node=walker.currentNode;
    nodes.push({node,start:length});
    length+=node.length;
  }
  function span(start,end) {
    const a=nodes.find(t=>t.start+t.node.length>start);
    const b=nodes.find(t=>t.start+t.node.length>=end);
    if(!a||!b||start<0||end<=start)return;
    const r=document.createRange();
    r.setStart(a.node,start-a.start);r.setEnd(b.node,end-b.start);
    return r;
  }
  let selection=null;
  if(q.pick){
    const caret=(x,y)=>{
      const r=document.caretRangeFromPoint(Math.max(0,Math.min(w-1,x)),Math.max(0,Math.min(h-1,y)));
      const part=nodes.find(t=>t.node===r?.startContainer);
      return part?{offset:part.start+r.startOffset,lo:part.start,hi:part.start+part.node.length}:null;
    };
    const [x,y,u,v]=q.pick;
    const a=caret(x,y),b=caret(u,v);
    if(a!==null && b!==null){
      const raw=body.textContent;
      const [first,last]=a.offset<=b.offset?[a,b]:[b,a];
      let lo=first.offset,hi=last.offset;
      const letter=c=>!!c && /[\p{L}\p{M}\p{N}’'-]/u.test(c);
      while(lo>first.lo && letter(raw[lo-1]))lo--;
      while(hi<last.hi && letter(raw[hi]))hi++;
      while(lo<hi && /\s/u.test(raw[lo]))lo++;
      while(hi>lo && /\s/u.test(raw[hi-1]))hi--;
      if(hi>lo && hi-lo<=4096)selection=[lo,hi,raw.slice(lo,hi)];
    }
  }
  // Preview and release use exactly the same word boundaries. While dragging,
  // return only the selected line boxes; the page itself does not change.
  // Rows of this view that end up on screen.
  let [lo,hi]=q.view||[0,h];
  function lineBoxes(selected){
    const boxes=[];

    if(selected)for(const rect of selected.getClientRects()){
      const x=Math.max(0,rect.left),y=Math.max(lo,rect.top);
      const width=Math.min(w,rect.right)-x,height=Math.min(hi,rect.bottom)-y;
      if(width>0 && height>0)boxes.push([x,y,width,height]);
    }
    return boxes;
  }
  // Text as the page shows it: collapsed whitespace and a break between paragraphs.
  function plain(range){
    const s=getSelection();
    s.removeAllRanges();s.addRange(range);
    const text=s.toString();
    s.removeAllRanges();
    return text.trim();
  }
  const boxes=lineBoxes(selection && span(selection[0],selection[1]));
  if(q.op==='preview' && !q.countOnly && !q.measure){
    return {boxes,selection};
  }
  const [original, pages, size, sans, margin, theme, leading, spacing] = q.style;
  const side = Math.min(w / 5, [16, 40, 76][margin]);
  const inset = Math.max(side, (w - [960, 760, 610][margin]) / 2);
  const [paper, ink] = [['#fffefa','#282b26'],['#f6ead1','#392f21'],['#202522','#eeeae2']][theme];
  if (!globalThis.sheet) {
    globalThis.sheet = document.createElementNS('http://www.w3.org/1999/xhtml','style');
    document.head.appendChild(sheet);
  }
  // Image-only spine documents should fit on one screen, even when the
  // source sets the wrapper to 100vh plus margins.
  const plate = document.images.length===1 && !body.textContent.trim();
  const css = `
    ::highlight(hanni1){color:#272113;background-color:#ffe184}
    ::highlight(hanni2){color:#11291a;background-color:#9fe1b6}
    ::highlight(hanni3){color:#102439;background-color:#a5d5ff}
    ::highlight(hanni4){color:#43182b;background-color:#ffb7ce}
    ::highlight(hanni5){color:#fff;background-color:#276658}
    html {scroll-behavior:auto!important; scrollbar-width:none!important; overflow:hidden!important}
    body {box-sizing:border-box!important; margin:0!important; padding:18px ${inset}px ${q.flow?72:18}px!important;
          ${pages ? `height:${h}px!important;column-width:${w-2*inset}px!important;
          column-gap:${2*inset}px!important;column-fill:auto!important;` : ''}}
    img,svg,video {max-width:100%!important;max-height:${h-40}px!important;object-fit:contain}
    ${plate ? `body, body *:has(img) {margin:0!important;padding:0!important;height:auto!important;min-height:0!important;line-height:0!important}
    body{padding:18px 0!important}
    body img {display:block!important;width:100%!important;height:${h-40}px!important;object-fit:contain!important;margin:0 auto!important}` : ''}
    ${original ? '' : `
    html,body {background:${paper}!important;color:${ink}!important}
    body,body *:not(svg *) {font-family:${sans?'sans-serif':'serif'}!important;
        line-height:${[1.25,1.55,1.9][leading]}!important;letter-spacing:${[0,.04,.09][spacing]}em!important;
        color:${ink}!important;background-color:transparent!important}
    body,p,li,div,span,blockquote {font-size:${size}px!important}
    p {text-indent:0!important;margin:0 0 .65em!important}
    a {text-decoration:underline!important}
    `}`;
  if (sheet.textContent !== css) sheet.textContent = css;
  // The columns end without the margin of the last page, so it could not be scrolled into
  // place: it showed off center and going back from it skipped a page. Make room for it.
  // Measuring without that room moves the page: remember where it was.
  const [wasX,wasY] = [scrollX,scrollY];
  globalThis.room?.remove();
  if (pages) {
    const whole = Math.ceil((root.scrollWidth-1)/w)*w;
    globalThis.room ||= document.createElementNS('http://www.w3.org/1999/xhtml','div');
    room.setAttribute('aria-hidden','true');
    const look={all:'initial',position:'absolute',left:'0',top:'0',width:whole+'px',height:'1px',
      visibility:'hidden','pointer-events':'none'};
    for(const [name,value] of Object.entries(look))room.style.setProperty(name,value,'important');
    root.appendChild(room);
  }
  const maxX = Math.max(0,root.scrollWidth-w), maxY = Math.max(0,root.scrollHeight-h);
  let tall = root.scrollHeight;
  if (q.flow && tall<=h) {
    const all=document.createRange();all.selectNodeContents(body);
    tall=Math.min(h,Math.ceil(Math.max(body.getBoundingClientRect().bottom,all.getBoundingClientRect().bottom)+scrollY));
  }
  const end = q.flow ? Math.max(0,tall-h) : plate ? 0 : pages ? maxX : maxY;
  const step = pages ? w : Math.max(1,h-42);
  const count = Math.ceil(end/step)+1;
  if(q.countOnly) return {count};
  const clamp = n => Math.min(end,Math.max(0,n));
  const axis = rect => pages ? rect.left + scrollX : rect.top + scrollY;
  // Whole pixels: a fraction less than before would already count as the previous page.
  const snap = n => pages ? Math.floor(Math.max(0,n)/w)*w : Math.round(n);
  const range = document.createRange();
  const PICTURE = 1500000000, pictures = Array.from(document.querySelectorAll('img,svg'));
  function box(offset) {
    if (offset>=PICTURE) return pictures[offset-PICTURE]?.getBoundingClientRect();
    const part=nodes.find(t=>t.start+t.node.length>offset);
    if (!part) return;
    range.setStart(part.node,offset-part.start);
    range.setEnd(part.node,offset-part.start+1);
    return range.getBoundingClientRect();
  }
  function locate(offset,shift) {
    const rect=box(offset);
    if (!rect) return 0;
    return snap(axis(rect)+(pages?0:shift?shift/1000*rect.height:-8));
  }
  let pos=pages?wasX:wasY;
  const op=q.measure||q.op;
  if(op==='layout') {
    if(q.anchor>=0) pos=q.anchor===0&&!q.shift?0:locate(q.anchor,q.shift);
    else if(q.legacy) pos=q.legacy;
    else if(q.quote){
      const offset=body.textContent.indexOf(q.quote);
      pos=offset<0?0:locate(offset);
    } else pos=0;
  }
  if(op==='start'||op==='last'||op==='link'){
    const dest=document.getElementById(op==='link'?q.quote:q.fragment);
    pos=op==='last'?end:dest?snap(axis(dest.getBoundingClientRect())):0;
  }
  if(q.op==='proof') pos=step*q.delta;
  if(op==='jump') {
    // The same share of the document that the progress bar shows for a page.
    const share=q.delta/10000;
    pos=pages?step*(Math.max(1,Math.ceil(share*count))-1):end*share;
  }
  if(q.op==='turn') pos+=step*q.delta;
  if(q.op==='scroll') pos+=pages?step*Math.sign(q.delta):q.delta;
  if(q.measure) return {pos:Math.round(pos),size:tall};
  if(q.op==='show') pos=q.pos;
  else pos=pos>=end?end:clamp(snap(pos));
  scrollTo(pages?pos:0,pages?0:pos);
  // A corner in a color of this request. Once it is in a capture, so is this layout.
  if(q.stamp){
    if(!globalThis.stamp){
      globalThis.stamp=document.createElementNS('http://www.w3.org/1999/xhtml','div');
      stamp.setAttribute('aria-hidden','true');
    }
    if(!stamp.isConnected)root.appendChild(stamp);
    const look={all:'initial',position:'fixed',left:'0',top:'0',width:'2px',height:'2px',
      'z-index':'2147483647','pointer-events':'none',background:q.stamp};
    for(const [name,value] of Object.entries(look))stamp.style.setProperty(name,value,'important');
  } else globalThis.stamp?.remove();
  if(q.op==='show'){
    const shift=scrollY-pos;
    lo=Math.max(0,-shift);hi=Math.min(h,q.until-shift);
  }
  const visible=r=>r.bottom>lo && r.top<hi && r.right>0 && r.left<w;
  let anchor=-1, first=null, text='';
  for (const {node,start} of nodes) {
    if (!node.data.trim()) continue;
    range.selectNodeContents(node);
    if (!visible(range.getBoundingClientRect())) continue;
    const rects=Array.from(range.getClientRects());
    const line=rects.findIndex(visible);
    if (line<0) continue;
    // Find the first visible character even in paragraphs spanning many pages.
    function boundary(after) {
      let a=0,b=node.length;
      while(a<b) {
        const mid=(a+b)>>1;
        range.setStart(node,mid);range.setEnd(node,mid+1);
        const r=range.getBoundingClientRect();
        if (pages ? (after?r.left>=w:r.right>0) : (after?r.top>=hi:r.bottom>lo)) b=mid;
        else a=mid+1;
      }
      return a;
    }
    const from=line===0?0:boundary(false);
    if(anchor<0){anchor=start+from;first=node;}
    text+=node.data.slice(from,visible(rects.at(-1))?node.length:boundary(true))+' ';
    if(text.length>12000)break;
  }
  if(!text.trim())text=Array.from(document.images).filter(i=>visible(i.getBoundingClientRect())).map(i=>i.alt||'Illustration').join(' ');
  // A picture above the text, or alone, is the place to come back to while most of it shows.
  const picture=pictures.findIndex(p=>{
    const r=p.getBoundingClientRect();
    if(!visible(r) || first && !(p.compareDocumentPosition(first)&Node.DOCUMENT_POSITION_FOLLOWING))return false;
    const shown=(Math.min(r.right,w)-Math.max(r.left,0))*(Math.min(r.bottom,hi)-Math.max(r.top,lo));
    return shown*2>=Math.min(r.width,w)*Math.min(r.height,hi-lo);
  });
  // The text after it, to count the words that remain.
  let after=Math.max(0,anchor);
  if(picture>=0){
    anchor=PICTURE+picture;
    if(!first)after=nodes.find(t=>pictures[picture].compareDocumentPosition(t.node)&Node.DOCUMENT_POSITION_FOLLOWING)?.start??length;
  }
  const kept=['layout','refresh','select'].includes(q.op) && q.anchor>=0;
  // A document without anything on screen leaves the place to the next one.
  if(!q.flow || anchor>=0)anchor=kept?q.anchor:pos===0||anchor<0?0:anchor;
  let shift=kept?q.shift??0:0;
  if(!kept && !pages && (anchor>0 || q.flow && anchor===0 && pos!==0)){
    const r=box(anchor);
    if(r?.height>0)shift=Math.round((pos-axis(r))/r.height*1000)||1;
  }
  // Where each word and picture is, so the reader can carry them to the next layout.
  // Scripts without spaces go letter by letter.
  const words=[];
  const cjk='\\u3000-\\u30ff\\u3400-\\u9fff\\uac00-\\ud7af\\uff00-\\uffef';
  const word=new RegExp(`[^\\s${cjk}]+|[${cjk}]`,'gu');
  if(q.op!=='proof')for(const {node,start} of nodes){
    if(words.length>4000)break;
    if(!node.data.trim())continue;
    range.selectNodeContents(node);
    const all=Array.from(range.getClientRects());
    if(!all.some(visible))continue;
    for(const m of node.data.matchAll(word)){
      range.setStart(node,m.index);range.setEnd(node,m.index+m[0].length);
      Array.from(range.getClientRects()).forEach((r,i)=>{
        if(i<8 && visible(r))words.push([(start+m.index)*8+i,r.left,r.top,r.width,r.height]);
      });
    }
  }
  Array.from(document.images).forEach((image,i)=>{
    const r=image.getBoundingClientRect();
    if(!visible(r) || !image.naturalWidth)return;
    // The picture may be smaller than its box.
    const k=Math.min(r.width/image.naturalWidth,r.height/image.naturalHeight);
    const iw=image.naturalWidth*k, ih=image.naturalHeight*k;
    words.push([-1-i,r.left+(r.width-iw)/2,r.top+(r.height-ih)/2,iw,ih]);
  });
  const page=pos>=end?count:Math.max(0,Math.floor(pos/step))+1;
  if(q.op==='proof') return {page,count,proofX:scrollX};
  const links=[];
  for(const a of document.querySelectorAll('a[href]')){
    try{
      const u=new URL(a.getAttribute('href'),document.baseURI);
      if(u.protocol!=='hanni:'||u.host!=='book')continue;
      for(const r of a.getClientRects())if(visible(r)&&links.length<64)
        links.push([r.left,r.top,r.right,r.bottom,decodeURIComponent(u.pathname.slice(1)),decodeURIComponent(u.hash.slice(1))]);
    }catch{}
  }
  // Resolve the active TOC label when scrolling a multi-chapter XHTML file.
  let section=q.section;
  if(['scroll','turn','link','jump','show'].includes(q.op)) {
    for(const [index,id] of q.targets||[]) {
      const el=document.getElementById(id);
      if(el && snap(axis(el.getBoundingClientRect()))<=pos+1)section=index;
    }
  }
  // CSS Highlights leave the publisher DOM, pagination and offsets intact.
  const ranges=[],copies=[];
  const marked=[[],[],[],[],[],[]];
  for(const [start,end,color] of q.marks||[]){
    const r=span(start,end);
    if(r && marked[color]){
      marked[color].push(r);
      const lines=color===5?[]:lineBoxes(r);
      if(lines.length){ranges.push([start,end,lines]);copies.push([start,end,plain(r)]);}
    }
  }
  CSS.highlights.clear();
  for(let i=1;i<marked.length;i++)if(marked[i].length)
    CSS.highlights.set('hanni'+i,new Highlight(...marked[i]));
  if(selection)copies.push([selection[0],selection[1],plain(span(selection[0],selection[1]))]);
  const remaining=body.textContent.slice(after).trim().split(/\s+/u).filter(Boolean).length;
  return {words,visible:ranges,copies,boxes,selection,remaining,links,section:section??0,anchor,shift,
          pos,size:tall,scroll:scrollY,page,count,text:text.slice(0,12000),top:pos<=0,bottom:pos>=end-1};
})
