// Shared behaviour for the three design mockups. Sample mail only; nothing leaves the page.
// Each page defines UI = { name, accents, inline?, panes?, side(nav), list(groups), row(m) } before calling start(UI).
const P = {
  archive: 'M3 5h18v4H3zM5 9v10h14V9M10 13h4', trash: 'M4 7h16M9 7V4h6v3M6 7l1 13h10l1-13M10 11v5M14 11v5',
  star: 'M12 3.5l2.6 5.5 6 .8-4.400 4.100 1.100 6L12 17l-5.300 2.900 1.100-6-4.400-4.100 6-.8z',
  reply: 'M9 6L4 11l5 5M4 11h10a6 6 0 016 6v2', forward: 'M15 6l5 5-5 5M20 11H10a6 6 0 00-6 6v2',
  all: 'M7 6l-5 5 5 5M12 6l-5 5 5 5M7 11h8a6 6 0 016 6v2', pen: 'M4 20l1-4L16 5l3 3L8 19zM14 7l3 3',
  search: 'M11 4a7 7 0 100 14 7 7 0 000-14zM16 16l5 5', clip: 'M20 11l-8 8a5 5 0 01-7-7l8.500-8.500a3.300 3.300 0 014.700 4.700L10 16.500a1.600 1.600 0 01-2.300-2.300L15 7',
  mail: 'M3 6h18v12H3zM3 7l9 7 9-7', check: 'M5 12l5 5 9-10', close: 'M6 6l12 12M18 6L6 18', back: 'M14 5l-7 7 7 7',
  gear: 'M4 7h10M18 7h2M4 17h2M10 17h10M16 5v4M8 15v4', image: 'M4 5h16v14H4zM4 16l5-5 4 4 3-3 4 4M15 9h.01', undo: 'M8 5L4 9l4 4M4 9h10a5 5 0 010 10H9',
  file: 'M6 3h8l4 4v14H6zM14 3v4h4', inbox: 'M4 13l3-8h10l3 8v6H4zM4 13h5l1 2h4l1-2h5', sent: 'M4 12L20 4l-5 16-3-7zM12 13l8-9', down: 'M7 10l5 5 5-5', up: 'M7 14l5-5 5 5', plus: 'M12 5v14M5 12h14', keys: 'M3 7h18v10H3zM7 11h.01M11 11h.01M15 11h.01M8 14h8'
};
const icon = n => `<svg class="i" viewBox="0 0 24 24" aria-hidden="true"><path d="${P[n]}"/></svg>`;
const esc = s => String(s).replace(/[&<>"']/g, c => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' })[c]);
const $ = s => document.querySelector(s);
const calm = () => S.motion === 'off' || matchMedia('(prefers-reduced-motion: reduce)').matches;
const btn = (act, ic, label, cls = '') => `<button type="button" class="ib ${cls}" data-do="${act}" aria-label="${label}" title="${label}">${icon(ic)}</button>`;

const ACC = [
  { id: 'home', name: 'Home', ini: 'H', c: ['#2461c4', '#8db8ff'], addr: 'mara@fernhill.example', sig: 'Mara' },
  { id: 'work', name: 'Work', ini: 'W', c: ['#b24a0c', '#ffb07a'], addr: 'm.lindqvist@halden.example', sig: 'Mara Lindqvist\nExhibitions, Halden Maritime Museum' },
  { id: 'club', name: 'Rowing club', ini: 'R', c: ['#0b7265', '#6fd6c5'], addr: 'secretary@otterrow.example', sig: 'Mara, club secretary' }
];
const BICON = { inbox: 'inbox', star: 'star', drafts: 'pen', sent: 'sent', archive: 'archive', trash: 'trash' };
const BOXES = [['inbox', 'Inbox'], ['star', 'Starred'], ['drafts', 'Drafts'], ['sent', 'Sent'], ['archive', 'Archive'], ['trash', 'Trash']];
const day = n => { const d = new Date(); d.setDate(d.getDate() - n); return d; };
const one = (who, time, text) => ({ who, time, text });
let M = [
  { id: 1, acc: 'work', from: 'Tomas Reve', addr: 't.reve@halden.example', subj: 'Lighthouse lens arrives Thursday', d: 0, t: '09:42', unread: 1, star: 1,
    att: [['crate-drawing.pdf', '1.8 MB', 'pdf'], ['lens-photos.zip', '24 MB', 'zip']],
    msgs: [one('Mara Lindqvist', 'Yesterday 16:10', 'Do we have a firm date for the lens? The floor needs two days to cure before we can put 900 kg on it.'),
      one('Tomas Reve', '09:42', 'Thursday, between 10 and 12. The driver needs the loading bay clear and someone who can sign for it.\n\nThe crate is 2.1 m tall, so the east doors are the only way in. I have attached the drawing and photos from the workshop. Can you confirm the floor will be ready by then?')] },
  { id: 2, acc: 'club', from: 'Ines Okafor', addr: 'ines@otterrow.example', subj: 'Boat 4 has a cracked rigger', d: 0, t: '08:57', unread: 1,
    att: [['rigger.jpg', '3.1 MB', 'image']],
    msgs: [one('Ines Okafor', '08:57', 'Found it this morning before we went out. Bow side, second seat. Nobody was hurt, but the boat should stay on the rack until it is welded.\n\nI can drive it to the workshop on Saturday if you can lend me the trailer key.')] },
  { id: 3, acc: 'home', from: 'Fernhill Library', addr: 'loans@library.example', subj: 'Two books are due on Friday', d: 0, t: '08:15', unread: 1, remote: 1,
    msgs: [one('Fernhill Library', '08:15', 'These loans end on Friday:\n\nThe Shipping Forecast, a history\nKnots for small boats\n\nYou can renew both once more online, or return them through the slot by the side door at any hour.')] },
  { id: 4, acc: 'work', from: 'Priya Nand', addr: 'p.nand@halden.example', subj: 'Wall text, third draft', d: 0, t: '07:30',
    att: [['wall-text-v3.md', '6 KB', 'text']],
    msgs: [one('Priya Nand', 'Monday 11:20', 'Second draft is in the shared folder. The keeper section still runs long.'),
      one('Mara Lindqvist', 'Yesterday 09:05', 'Much better. Could the keeper section open with the 1911 storm? It is the part people stop for.'),
      one('Priya Nand', '07:30', 'Done, and it saved forty words. The storm now opens the panel and the timetable moves to the side.\n\nIf you are happy with it, I will send it to the printer at noon.')] },
  { id: 5, acc: 'home', from: 'Jonas Lindqvist', addr: 'jonas@lindqvist.example', subj: 'Sunday lunch, and the ladder', d: 1, t: '19:48', star: 1,
    msgs: [one('Jonas Lindqvist', '19:48', 'Come at one. Bring the ladder if it fits in the car, the gutter has finally given up.\n\nWe have potatoes. We do not have dessert.')] },
  { id: 6, acc: 'club', from: 'Regatta office', addr: 'entries@regatta.example', subj: 'Entries close on the 14th', d: 1, t: '15:02', unread: 1,
    att: [['entry-form.pdf', '220 KB', 'pdf']],
    msgs: [one('Regatta office', '15:02', 'Your club has two crews entered so far. Please send the names of the coxes and any changes to the crews before entries close on the 14th.\n\nLate changes are accepted on the day for a fee.')] },
  { id: 7, acc: 'work', from: 'Halden Print', addr: 'orders@haldenprint.example', subj: 'Proof ready for poster 2206', d: 1, t: '11:36', remote: 1,
    msgs: [one('Halden Print', '11:36', 'The proof for order 2206 is ready. Check the blue in the lower third: it prints darker on uncoated stock than it looks on screen.\n\nWe start the run once you approve it.')] },
  { id: 8, acc: 'home', from: 'Elin Marsh', addr: 'elin@marsh.example', subj: 'Photos from the crossing', d: 2, t: '21:10',
    att: [['deck.jpg', '4.4 MB', 'image']],
    msgs: [one('Elin Marsh', '21:10', 'Here is the best one. You are the blur on the left.\n\nI still cannot believe the ferry sailed in that.')] },
  { id: 9, acc: 'work', from: 'Facilities', addr: 'facilities@halden.example', subj: 'East doors: new code from Wednesday', d: 2, t: '14:25',
    msgs: [one('Facilities', '14:25', 'The code for the east doors changes on Wednesday at 06:00. Collect the new one from the front desk. We do not send codes by email.')] },
  { id: 10, acc: 'club', from: 'Sam Achterberg', addr: 'sam@otterrow.example', subj: 'Can I swap my Tuesday session?', d: 2, t: '10:08',
    msgs: [one('Sam Achterberg', '10:08', 'I have an exam on Tuesday morning. Could I row with the Thursday group this week instead?')] },
  { id: 11, acc: 'home', from: 'Northline Rail', addr: 'tickets@northline.example', subj: 'Your booking for the 21st', d: 4, t: '17:33',
    att: [['tickets.pdf', '96 KB', 'pdf']],
    msgs: [one('Northline Rail', '17:33', 'Your seats are booked: coach C, seats 41 and 42, leaving at 08:12.\n\nThe tickets are attached. You can show them on your phone or print them.')] },
  { id: 12, acc: 'work', from: 'Tomas Reve', addr: 't.reve@halden.example', subj: 'Insurance papers for the loan', d: 4, t: '13:19',
    msgs: [one('Tomas Reve', '13:19', 'The lender has signed. The original is in the registrar’s safe, and we are covered from the moment the crate leaves their workshop.')] },
  { id: 13, acc: 'home', from: 'Mara Lindqvist', addr: 'mara@fernhill.example', subj: 'Re: Trailer key', d: 1, t: '12:00', box: 'sent', msgs: [one('Mara Lindqvist', '12:00', 'It is on the hook behind the door.')] }
].map(m => ({ box: 'inbox', att: [], ...m }));

const S = { acc: 'all', box: 'inbox', q: '', sel: new Set(), cur: 1, open: true, imgs: new Set(), density: 'regular', theme: 'system', pane: 'right', size: 15, accent: 0, motion: 'on', delay: 10, state: 'normal' };
let UI, undoOp = null, draft = null, outbox = [], nextId = 100, lastOpen = null;

const ld = c => `light-dark(${c[0]},${c[1]})`;
const count = (box, a) => M.filter(m => m.box === box && (box === 'drafts' || m.unread) && (a === 'all' || m.acc === a)).length;
const TONES = [['#dbe6f8', '#2b3c58'], ['#f7e0d0', '#523626'], ['#d5ebe6', '#24463f'], ['#ece0f2', '#443350'], ['#f3e6bf', '#4a3f1f'], ['#f6dbe0', '#532e37']];
const face = n => `<span class="face" aria-hidden="true" style="background:${ld(TONES[[...n].reduce((a, c) => a + c.charCodeAt(0), 0) % 6])}">${esc(n.split(' ').map(w => w[0]).slice(0, 2).join(''))}</span>`;
const dot = a => `<i class="dot" style="background:${a === 'all' ? 'currentColor' : ld(acc(a).c)}"></i>`;
const tag = m => S.acc === 'all' ? `<span class="tag" title="${esc(acc(m.acc).addr)}">${dot(m.acc)}<em>${acc(m.acc).name}</em></span>` : '';
const single = () => innerWidth <= (UI.one || 1000);
const acc = id => ACC.find(a => a.id === id);
const snip = m => m.msgs.at(-1).text.replace(/\s+/g, ' ');
const inBox = m => S.box === 'star' ? m.star && m.box !== 'trash' : m.box === S.box;
const visible = () => S.state === 'empty' || S.state === 'loading' ? [] : M.filter(m => {
  if (S.acc !== 'all' && m.acc !== S.acc) return false;
  if (S.q) return S.q.toLowerCase().split(/\s+/).every(w => (m.from + ' ' + m.subj + ' ' + m.msgs.map(x => x.text).join(' ')).toLowerCase().includes(w));
  return inBox(m);
}).sort((a, b) => a.d - b.d || b.t.localeCompare(a.t));
const groups = () => { const g = []; for (const m of visible()) (g.at(-1)?.d === m.d ? g.at(-1) : (g.push({ d: m.d, date: day(m.d), items: [] }), g.at(-1))).items.push(m); return g; };
const dayName = d => d === 0 ? 'Today' : d === 1 ? 'Yesterday' : day(d).toLocaleDateString('en-GB', { weekday: 'long' });
const unread = a => M.filter(m => m.unread && m.box === 'inbox' && (a === 'all' || m.acc === a)).length;
const nav = () => ({
  boxes: BOXES.map(([id, name]) => ({ id, name, on: !S.q && S.box === id, n: id === 'inbox' ? unread(S.acc) : id === 'drafts' ? M.filter(m => m.box === 'drafts').length : 0 })),
  accounts: [{ id: 'all', name: 'All inboxes' }, ...ACC].map(a => ({ ...a, on: S.acc === a.id, n: unread(a.id), warn: S.state === 'signin' && a.id === 'work' }))
});

// ---- pieces shared by every direction
const hit = m => `<button type="button" class="hit" data-do="open" tabindex="${m.id === S.cur ? 0 : -1}" aria-label="${esc(`${m.unread ? 'Unread. ' : ''}${m.from}: ${m.subj}${S.acc === 'all' ? '. ' + acc(m.acc).name : ''}`)}"${m.id === S.cur ? ' aria-current="true"' : ''}></button>`;
const tick = m => `<button type="button" class="tick" data-do="tick" role="checkbox" aria-checked="${S.sel.has(m.id)}" aria-label="Select ${esc(m.subj)}" tabindex="-1">${icon('check')}</button>`;
const quick = m => `<span class="quick">${btn('archive', 'archive', 'Archive')}${btn('trash', 'trash', 'Delete')}${btn('unread', 'mail', m.unread ? 'Mark as read' : 'Mark as unread')}</span>`;
const rowCls = m => `row${m.unread ? ' unread' : ''}${m.id === S.cur ? ' cur' : ''}${S.sel.has(m.id) ? ' sel' : ''}`;
const paras = t => t.split('\n\n').map(p => `<p>${esc(p).replace(/\n/g, '<br>')}</p>`).join('');
const tools = m => `<div class="tools" role="toolbar" aria-label="Message">${btn('back', 'back', 'Back to list', 'backb')}${btn('reply', 'reply', 'Reply')}${btn('replyall', 'all', 'Reply all')}${btn('forward', 'forward', 'Forward')}<span class="gap"></span>${btn('star', 'star', m.star ? 'Remove star' : 'Star', m.star ? 'lit' : '')}${btn('archive', 'archive', 'Archive')}${btn('trash', 'trash', 'Delete')}</div>`;
const remote = m => !m.remote ? '' : S.imgs.has(m.id) || S.imgs.has(m.addr)
  ? `<svg class="pic" viewBox="0 0 600 150" role="img" aria-label="Picture from ${esc(m.from)}"><rect width="600" height="150" fill="#c9dcd8"/><circle cx="470" cy="52" r="26" fill="#f4e6b8"/><path d="M0 105q75-24 150 0t150 0 150 0 150 0v45H0z" fill="#4c8291"/><path d="M0 122q75-20 150 0t150 0 150 0 150 0v28H0z" fill="#2c5c6c"/><path d="M210 104h120l-18 24h-84zM268 100V40l46 56z" fill="#f7f7f2"/></svg>`
  : `<div class="blocked">${icon('image')}<span>Remote images are blocked, so the sender can’t see that you opened this.</span><button type="button" class="tb" data-do="imgonce">Load once</button><button type="button" class="tb" data-do="imgalways">Always for this sender</button></div>`;
const atts = m => !m.att.length ? '' : `<ul class="atts">${m.att.map(([n, s, k], i) => `<li><button type="button" data-do="preview:${i}">${icon(k === 'image' ? 'image' : 'file')}<b>${esc(n)}</b><small>${s}</small></button></li>`).join('')}</ul>`;
const thread = m => m.msgs.map((x, i) => i < m.msgs.length - 1
  ? `<details class="old"><summary><b>${esc(x.who)}</b><span>${esc(x.text.replace(/\s+/g, ' '))}</span><time>${x.time}</time></summary>${paras(x.text)}</details>`
  : `<article class="msg"><header>${UI.faces ? face(x.who) : ''}<b>${esc(x.who)}</b> <span>${esc(m.addr)}</span><time>${m.d ? dayName(m.d) + ' ' : ''}${esc(x.time.split(' ').at(-1))}</time><small>To ${esc(acc(m.acc).addr)} ${dot(m.acc)} ${acc(m.acc).name}</small></header>${remote(m)}${paras(x.text)}</article>`).join('') + atts(m) +
  `<div class="replybar"><button type="button" class="tb main" data-do="reply">${icon('reply')}Reply</button><button type="button" class="tb" data-do="forward">${icon('forward')}Forward</button></div>`;
const nothing = () => S.state === 'loading'
  ? `<div class="skel" role="status" aria-label="Loading mail">${'<i></i>'.repeat(7)}</div>`
  : `<div class="empty"><h2>${S.q ? 'No mail matches your search' : S.box === 'inbox' ? 'Inbox is empty' : 'Nothing here yet'}</h2><p>${S.q ? 'Try fewer words, or search all inboxes.' : S.box === 'inbox' ? 'New mail appears here as soon as it arrives.' : 'Messages you move here will show up in this folder.'}</p>${S.q ? '<button type="button" class="tb" data-do="clearq">Clear search</button>' : `<button type="button" class="tb" data-do="compose">${icon('pen')}Write a message</button>`}</div>`;

// ---- render with FLIP: measure, replace, then animate from the old position using transform only
const MS = 180, EASE = 'cubic-bezier(.2,.7,.2,1)';
function render() {
  const was = new Map([...document.querySelectorAll('#list [data-id]')].map(e => [e.dataset.id, e.getBoundingClientRect().top]));
  const f = document.activeElement, key = f?.closest('#side,#barl,#list,#reader,#bulk') && f.dataset.do, fid = f?.closest('[data-id]')?.dataset.id;
  const items = visible();
  if (!items.some(m => m.id === S.cur)) { S.cur = items[0]?.id ?? null; if (!S.cur) S.open = false; }
  const m = M.find(x => x.id === S.cur);
  $('#side').innerHTML = UI.side(nav());
  if ($('#menu')) $('#menu').innerHTML = UI.menu(nav());
  $('#list').innerHTML = items.length ? UI.list(groups()) : nothing();
  const r = $('#reader'), ok = S.open && m ? m.id : null;
  if (r) {
    r.innerHTML = ok ? UI.reader(m) : `<div class="empty"><h2>No message open</h2><p>Pick one from the list, or press J and K to move through it.</p></div>`;
    if (ok !== lastOpen) { r.scrollTop = 0; if (ok && !calm()) r.firstElementChild?.animate([{ opacity: 0, transform: UI.enter || 'translateY(8px)' }, { opacity: 1, transform: 'none' }], { duration: UI.enterMs || 160, easing: EASE }); }
  } else if (ok !== lastOpen && ok && !calm()) $('#list .letter')?.animate([{ opacity: 0, transform: 'translateY(-10px)' }, { opacity: 1, transform: 'none' }], { duration: 200, easing: EASE });
  lastOpen = ok;
  const b = $('#bulk'); b.hidden = !S.sel.size;
  b.innerHTML = S.sel.size ? `<b>${S.sel.size} selected</b>${btn('archive', 'archive', 'Archive selected')}${btn('trash', 'trash', 'Delete selected')}${btn('unread', 'mail', 'Toggle read')}${btn('star', 'star', 'Star selected')}<button type="button" class="tb" data-do="clear">Clear</button>` : '';
  const n = $('#banner'), bt = { offline: ['You’re offline. Saved mail is still here, and anything you send waits until you reconnect.', 'Try again'], signin: ['Microsoft needs you to sign in again for Work. Your other accounts keep updating.', 'Sign in'], error: ['Rowing club can’t connect: the server refused the password.', 'Update password'] }[S.state];
  n.hidden = !bt; n.innerHTML = bt ? `<span>${bt[0]}</span><button type="button" class="tb" data-do="fix">${bt[1]}</button>` : '';
  document.body.dataset.open = !!ok; document.body.dataset.sel = !!S.sel.size;
  if (!calm()) for (const e of document.querySelectorAll('#list [data-id]')) {
    const y = was.get(e.dataset.id), dy = y === undefined ? 0 : y - e.getBoundingClientRect().top;
    if (dy && Math.abs(dy) < 1200) e.animate([{ transform: `translateY(${dy}px)` }, { transform: 'none' }], { duration: MS, easing: EASE });
  }
  if (key) (document.querySelector(`${fid ? `[data-id="${fid}"] ` : ''}[data-do="${key}"]`) || $('.row.cur .hit'))?.focus({ preventScroll: true });
}
function look() {
  const own = UI.follow && S.acc !== 'all' && acc(S.acc), r = document.documentElement, a = own ? ['', ...own.c] : UI.accents[S.accent];
  if (S.theme === 'system') r.style.colorScheme = ''; else r.style.colorScheme = S.theme;
  r.style.setProperty('--accent', `light-dark(${a[1]},${a[2]})`); r.style.setProperty('--on', `light-dark(${a[3] || '#fff'},${a[4] || '#111'})`);
  r.style.fontSize = S.size + 'px'; Object.assign(document.body.dataset, { density: S.density, pane: S.pane });
}

// ---- actions
const targets = id => S.sel.size ? [...S.sel] : [id ?? S.cur].filter(Boolean);
function change(ids, fn, text) {
  const snap = M.map(m => ({ ...m })), cur = S.cur, order = visible().map(m => m.id);
  M.filter(m => ids.includes(m.id)).forEach(fn);
  if (ids.includes(S.cur) && !visible().some(m => m.id === S.cur)) S.cur = order.slice(order.indexOf(cur) + 1).find(i => !ids.includes(i)) ?? order.find(i => !ids.includes(i)) ?? null;
  S.sel.clear(); undoOp = text && { text, back() { M = snap; S.cur = cur; } }; clearTimeout(change.t);
  if (text) change.t = setTimeout(() => { undoOp = null; toasts(); }, 7000);
  toasts(); render();
}
function toasts() {
  const t = $('#toasts');
  t.innerHTML = outbox.map(o => `<div class="toast send"><span>Sending to ${esc(o.to)} in <b data-left="${o.id}">${Math.ceil((o.at - Date.now()) / 1000)}</b> s</span><button type="button" class="tb" data-do="unsend:${o.id}">${icon('undo')}Undo</button><i class="run" style="animation-duration:${o.ms}ms;animation-delay:${o.at - o.ms - Date.now()}ms"></i></div>`).join('') +
    (undoOp ? `<div class="toast"><span>${esc(undoOp.text)}</span>${undoOp.back ? `<button type="button" class="tb" data-do="undo">${icon('undo')}Undo</button>` : ''}</div>` : '');
}
const say = text => { undoOp = { text }; clearTimeout(change.t); change.t = setTimeout(() => { undoOp = null; toasts(); }, 4000); toasts(); };
setInterval(() => {
  for (const o of [...outbox]) {
    const e = document.querySelector(`[data-left="${o.id}"]`); if (e) e.textContent = Math.max(0, Math.ceil((o.at - Date.now()) / 1000));
    if (Date.now() >= o.at && S.state !== 'offline') { outbox = outbox.filter(x => x !== o); deliver(o); }
  }
}, 200);
function deliver(o) {
  M.push({ id: nextId++, acc: o.acc, from: 'Mara Lindqvist', addr: acc(o.acc).addr, subj: o.subj || '(no subject)', d: 0, t: new Date().toTimeString().slice(0, 5), box: 'sent', att: o.att, msgs: [one('Mara Lindqvist', new Date().toTimeString().slice(0, 5), o.text || ' ')] });
  say('Message sent'); render();
}
const sigHtml = a => `<div class="sig">${esc(acc(a).sig).replace(/\n/g, '<br>')}</div>`;
function compose(d = {}) {
  if (draft) keep();
  const a = d.acc || (S.acc === 'all' ? 'home' : S.acc);
  draft = { acc: a, to: '', cc: '', subj: '', html: `<p><br></p>${sigHtml(a)}`, att: [], ...d };
  const c = $('#composer'), F = (id, l, v, x = '') => `<label class="f" for="${id}"><span>${l}</span><input id="${id}" value="${esc(v)}" autocomplete="off" ${x}></label>`;
  c.innerHTML = `<form><header><h2>${draft.subj ? esc(draft.subj) : 'New message'}</h2>${btn('closec', 'close', 'Close and keep as draft')}</header>
<label class="f" for="cfrom"><span>From</span><select id="cfrom">${ACC.map(x => `<option value="${x.id}"${x.id === a ? ' selected' : ''}>${x.name}, ${x.addr}</option>`).join('')}</select></label>
${F('cto', 'To', draft.to, 'inputmode="email"')}${F('ccc', 'CC', draft.cc)}${F('csubj', 'Subject', draft.subj)}
<div class="fmt" role="toolbar" aria-label="Formatting"><button type="button" class="ib" data-do="fmt:bold" aria-label="Bold"><b>B</b></button><button type="button" class="ib" data-do="fmt:italic" aria-label="Italic"><i>I</i></button><button type="button" class="ib" data-do="fmt:insertUnorderedList" aria-label="Bulleted list">${icon('gear').replace(P.gear, 'M9 6h11M9 12h11M9 18h11M4.500 6h.01M4.500 12h.01M4.500 18h.01')}</button><label class="ib" title="Attach files">${icon('clip')}<input id="cfile" type="file" multiple aria-label="Attach files"></label></div>
<div id="cbody" class="cbody" contenteditable="true" role="textbox" aria-multiline="true" aria-label="Message">${draft.html}</div><ul class="atts" id="catt"></ul>
<footer><button type="submit" class="tb main">Send</button><button type="button" class="tb" data-do="discard">Discard</button><span id="cnote" role="status"></span></footer></form>`;
  c.hidden = false; showAtt();
  if (!calm()) c.animate([{ opacity: 0, transform: UI.composerFrom || 'translateY(24px)' }, { opacity: 1, transform: 'none' }], { duration: 200, easing: EASE });
  $(draft.to ? '#cbody' : '#cto').focus();
}
const read = () => draft && Object.assign(draft, { acc: $('#cfrom').value, to: $('#cto').value.trim(), cc: $('#ccc').value.trim(), subj: $('#csubj').value.trim(), html: $('#cbody').innerHTML, text: $('#cbody').innerText.trim() });
const showAtt = () => { $('#catt').innerHTML = draft.att.map(([n, s], i) => `<li><button type="button" data-do="unatt:${i}" aria-label="Remove ${esc(n)}">${icon('file')}<b>${esc(n)}</b><small>${s}</small>${icon('close')}</button></li>`).join(''); };
const human = n => n > 1e6 ? (n / 1e6).toFixed(1) + ' MB' : Math.max(1, Math.round(n / 1e3)) + ' KB';
function attach(files) { let big = 0; for (const f of files) { draft.att.push([f.name, human(f.size), 'file']); big += f.size; } showAtt(); if (big > 2e7) $('#cnote').textContent = 'Over 20 MB. Many servers refuse mail this large.'; }
function shut() { draft = null; const c = $('#composer'); c.hidden = true; c.innerHTML = ''; $('.row.cur .hit')?.focus({ preventScroll: true }); }
function keep() { read(); const d = draft; if (d.to || d.subj || d.att.length || d.text !== acc(d.acc).sig) { M.push({ id: nextId++, acc: d.acc, from: d.to || 'No recipient', addr: d.to, subj: d.subj || '(no subject)', d: 0, t: new Date().toTimeString().slice(0, 5), box: 'drafts', att: d.att, draft: d, msgs: [one('Draft', '', d.text || ' ')] }); say('Saved in Drafts'); } shut(); render(); }
function send() {
  read(); const bad = (draft.to + ',' + draft.cc).split(',').map(s => s.trim()).filter(Boolean).find(s => !/^\S+@\S+\.\S+$/.test(s));
  if (!draft.to || bad) { $('#cnote').textContent = bad ? `“${bad}” is not a full email address.` : 'Add at least one recipient.'; $('#cto').focus(); return; }
  const o = { ...draft, id: nextId++, ms: S.delay * 1000, at: Date.now() + S.delay * 1000 }; shut();
  if (S.delay) { outbox.push(o); toasts(); } else deliver(o);
}
function dialog(title, body) { const d = $('#dialog'); d.innerHTML = `<header><h2>${title}</h2>${btn('closed', 'close', 'Close')}</header>${body}`; if (!d.open) d.showModal(); }
const seg = (k, label, opts) => `<fieldset><legend>${label}</legend>${opts.map(([v, t]) => `<label><input type="radio" name="${k}" id="${k}-${v}" value="${v}"${String(S[k]) === String(v) ? ' checked' : ''}><span>${t}</span></label>`).join('')}</fieldset>`;
const settings = () => dialog('Appearance', `<div class="set">${seg('theme', 'Theme', [['system', 'System'], ['light', 'Light'], ['dark', 'Dark']])}${seg('accent', 'Accent', UI.accents.map((a, i) => [i, a[0]]))}${seg('density', 'Density', [['compact', 'Compact'], ['regular', 'Regular'], ['roomy', 'Roomy']])}${UI.panes ? seg('pane', 'Reading pane', [['right', 'Right'], ['bottom', 'Below']]) : ''}${seg('size', 'Text size', [[14, 'Small'], [15, 'Medium'], [17, 'Large']])}${seg('motion', 'Motion', [['on', 'On'], ['off', 'Off']])}${seg('delay', 'Undo send', [[0, 'Off'], [5, '5 s'], [10, '10 s'], [30, '30 s']])}${seg('state', 'Preview a state', [['normal', 'Normal'], ['loading', 'Loading'], ['empty', 'Empty'], ['offline', 'Offline'], ['signin', 'Sign-in expired'], ['error', 'Error']])}</div><p class="note">Sample mail in a design mockup. Nothing is sent.</p>`);
const KEYS = [['J, K', 'Next, previous'], ['Enter', 'Open'], ['Esc', 'Close, go back'], ['C', 'Write'], ['R, A, F', 'Reply, reply all, forward'], ['E', 'Archive'], ['#', 'Delete'], ['U', 'Read or unread'], ['S', 'Star'], ['X', 'Select'], ['Z', 'Undo'], ['/', 'Search'], ['Ctrl 1–4', 'Switch account'], ['?', 'This list']];
const help = () => dialog('Keyboard shortcuts', `<dl class="keys">${KEYS.map(([k, t]) => `<div><dt>${k.split(', ').map(x => `<kbd>${x}</kbd>`).join(' ')}</dt><dd>${t}</dd></div>`).join('')}</dl>`);
const VIEW = { pdf: '<div class="sheet"><i></i><i></i><i></i><i></i><svg viewBox="0 0 200 110" aria-hidden="true"><path d="M50 8h100v94H50zM50 8l100 94M150 8L50 102M50 55h100" fill="none" stroke="#333" stroke-width="2"/></svg><i></i><i></i></div>',
  zip: '<ul class="tree"><li>lens-photos<ul><li>front.jpg <small>8.2 MB</small></li><li>side.jpg <small>7.9 MB</small></li><li>condition<ul><li>report.pdf <small>1.1 MB</small></li><li>notes.md <small>4 KB</small></li></ul></li></ul></li></ul>',
  text: '<pre>## The keeper\n\nOn 4 November 1911 the wind took the\nlantern glass at ten past two. Aksel Moe\nlit the lamp by hand every eight minutes\nuntil morning.</pre>',
  image: '<svg class="pic" viewBox="0 0 600 340" role="img" aria-label="Sample photo of a boat at sea"><rect width="600" height="340" fill="#b9d3d6"/><path d="M0 200q75-40 150 0t150 0 150 0 150 0v140H0z" fill="#4c8291"/><path d="M190 196h230l-34 48H226zM300 188V60l92 122z" fill="#f7f7f2"/><path d="M0 250q75-34 150 0t150 0 150 0 150 0v90H0z" fill="#2c5c6c"/></svg>' };
function answer(kind, m) {
  const who = kind === 'forward' ? '' : m.addr, quote = `<blockquote>${paras(m.msgs.at(-1).text)}</blockquote>`;
  compose({ acc: m.acc, to: who, subj: (kind === 'forward' ? 'Fwd: ' : 'Re: ') + m.subj.replace(/^(Re|Fwd): /, ''), html: `<p><br></p>${sigHtml(m.acc)}${quote}`, att: kind === 'forward' ? [...m.att] : [] });
}
function go(act, id) {
  const [a, x] = act.split(':'), m = M.find(k => k.id === (id ?? S.cur)), n = targets(id).length, many = n > 1 ? `${n} messages` : 'Message';
  const list = visible(), at = list.findIndex(k => k.id === S.cur), move = s => { const t = list[Math.min(list.length - 1, Math.max(0, at + s))]; if (t) { S.cur = t.id; if (!UI.inline && !UI.sheet && !single()) S.open = true; if (S.open && !UI.inline && !single()) t.unread = 0; if (UI.inline || UI.sheet && !S.open) S.open = UI.sheet ? false : S.open && t.id === lastOpen; render(); const h = $('.row.cur .hit'); h?.focus({ preventScroll: true }); h?.closest('.row').scrollIntoView({ block: 'nearest' }); } };
  switch (a) {
    case 'open': if (!m) return; if (m.draft) { M = M.filter(k => k !== m); compose(m.draft); return render(); } if (UI.inline && S.open && S.cur === m.id) S.open = false; else { S.cur = m.id; S.open = true; m.unread = 0; } return render();
    case 'back': S.open = false; render(); return $('.row.cur .hit')?.focus();
    case 'next': return move(1); case 'prev': return move(-1);
    case 'tick': if (!m) return; S.sel.has(m.id) ? S.sel.delete(m.id) : S.sel.add(m.id); return render();
    case 'clear': S.sel.clear(); return render();
    case 'archive': if (n) change(targets(id), k => k.box = 'archive', `${many} archived`); return;
    case 'trash': if (n) change(targets(id), k => k.box = 'trash', `${many} moved to Trash`); return;
    case 'unread': { const t = targets(id), to = M.some(k => t.includes(k.id) && k.unread) ? 0 : 1; if (n) change(t, k => k.unread = to); return; }
    case 'star': { const t = targets(id), to = M.some(k => t.includes(k.id) && !k.star) ? 1 : 0; if (n) change(t, k => k.star = to); return; }
    case 'undo': if (undoOp?.back) { undoOp.back(); undoOp = null; toasts(); render(); } else if (outbox.length) go('unsend:' + outbox.at(-1).id); return;
    case 'unsend': { const o = outbox.find(k => k.id == x); if (!o) return; outbox = outbox.filter(k => k !== o); toasts(); return compose(o); }
    case 'box': S.box = x; S.q = $('#q').value = ''; S.sel.clear(); S.open = false; return render();
    case 'pick': [S.box, S.acc] = x.split('/'); S.q = $('#q').value = ''; S.sel.clear(); S.open = false; return render();
    case 'acc': S.acc = x; look(); $('#menu')?.hidePopover?.(); S.sel.clear(); S.open = false; return render();
    case 'clearq': S.q = $('#q').value = ''; return render();
    case 'imgonce': S.imgs.add(m.id); return render(); case 'imgalways': S.imgs.add(m.addr); return render();
    case 'fix': S.state = 'normal'; say('Connected. Mail is up to date.'); return render();
    case 'compose': return compose(); case 'closec': return keep(); case 'discard': shut(); return say('Draft discarded');
    case 'reply': case 'replyall': case 'forward': return m && answer(a, m);
    case 'fmt': $('#cbody').focus(); return document.execCommand(x);
    case 'unatt': draft.att.splice(+x, 1); return showAtt();
    case 'preview': return dialog(esc(m.att[x][0]), `<div class="preview">${VIEW[m.att[x][2]] || VIEW.text}</div>`);
    case 'settings': return UI.settings ? UI.settings() : settings(); case 'help': return help(); case 'closed': return $('#dialog').close();
    case 'search': return $('#q').focus();
  }
}
function start(ui) {
  UI = ui;
  addEventListener('click', e => { const b = e.target.closest('[data-do]'); if (b) { const r = b.closest('[data-id]'); go(b.dataset.do, r ? +r.dataset.id : undefined); } });
  addEventListener('mousedown', e => { if (e.target.closest('.fmt button')) e.preventDefault(); });
  const map = { j: 'next', ArrowDown: 'next', k: 'prev', ArrowUp: 'prev', e: 'archive', '#': 'trash', Delete: 'trash', u: 'unread', s: 'star', x: 'tick', c: 'compose', r: 'reply', a: 'replyall', f: 'forward', z: 'undo', '/': 'search', '?': 'help' };
  addEventListener('keydown', e => {
    const slot = e.ctrlKey && !e.altKey && ['all', ...ACC.map(a => a.id)][e.key - 1];
    if (slot && !$('#dialog').open) { e.preventDefault(); return go('acc:' + slot); }
    if (e.ctrlKey || e.metaKey || e.altKey || $('#dialog').open) return;
    if (e.key === 'Escape') { if (draft) keep(); else if (UI.esc?.()) return; else if (e.target.id === 'q') { go('clearq'); e.target.blur(); } else if (S.sel.size) go('clear'); else if (S.open) go('back'); return; }
    if (e.target.closest('input,select,textarea,[contenteditable]')) return;
    if (map[e.key]) { e.preventDefault(); go(map[e.key]); }
  });
  $('#q').addEventListener('input', e => { S.q = e.target.value.trim(); render(); });
  $('#composer').addEventListener('submit', e => { e.preventDefault(); send(); });
  $('#composer').addEventListener('input', e => { if (['cto', 'ccc'].includes(e.target.id)) $('#cnote').textContent = ''; });
  $('#composer').addEventListener('change', e => { if (e.target.id === 'cfile') { attach(e.target.files); e.target.value = ''; } if (e.target.id === 'cfrom') { const s = $('#cbody .sig'); if (s) s.outerHTML = sigHtml(e.target.value); } });
  $('#composer').addEventListener('paste', e => { if (e.clipboardData.files.length) { e.preventDefault(); attach(e.clipboardData.files); } });
  addEventListener('dragover', e => e.preventDefault());
  addEventListener('drop', e => { e.preventDefault(); if (draft && e.dataTransfer.files.length) attach(e.dataTransfer.files); });
  $('#dialog').addEventListener('change', e => { const k = e.target.name; S[k] = ['accent', 'size', 'delay'].includes(k) ? +e.target.value : e.target.value; look(); render(); });
  $('#dialog').addEventListener('click', e => { if (e.target.id === 'dialog') e.target.close(); });
  const h = self.claude?.hot; h?.snapshot(() => ({ d: draft && read() })); h?.ready?.(d => { if (d?.d) compose(d.d); });
  if (UI.sheet || single()) S.open = false;
  if (S.open) M[0].unread = 0;
  if (UI.follow) S.accent = 0;
  look(); render();
}
