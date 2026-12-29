'use strict';
/* EPUBビューアー Mac版 画面側。Android版 MainActivity の表示まわりを移植（Tauri版）。 */

const $ = (id) => document.getElementById(id);
const readerRow = $('readerRow');
const frameLeft = $('frameLeft');
const frameRight = $('frameRight');
const emptyView = $('emptyView');
const topBar = $('topBar');
const bottomBar = $('bottomBar');
const clockView = $('clock');
const titleView = $('titleView');
const pageLabel = $('pageLabel');
const seekBar = $('seekBar');

let book = null;
let currentIdx = 0;
let currentFrac = 0;
let chapterPage = 0;
let chapterPages = 1;
let chapterProgress = 0;
let fontScale = 100;
let spreadMode = 0; // 0:自動(横長) 1:常に見開き 2:常に1ページ
let spreadOffset = 0;
let loadGen = 0;
let menuVisible = true;
let seeking = false;
let hideMenuTimer = null;
let toastTimer = null;
let appVersion = '';
let lastSpreadActive = false;
let resizeTimer = null;

function toast(message) {
  const el = $('toast');
  el.textContent = message;
  el.hidden = false;
  clearTimeout(toastTimer);
  toastTimer = setTimeout(() => { el.hidden = true; }, 2600);
}

function updateClock() {
  const now = new Date();
  const hh = String(now.getHours()).padStart(2, '0');
  const mm = String(now.getMinutes()).padStart(2, '0');
  clockView.textContent = hh + ':' + mm;
}
updateClock();
setInterval(updateClock, 10000);

// ---------- 表示まわり ----------
function isLandscape() {
  return window.innerWidth > window.innerHeight;
}

function spreadActive() {
  if (!book || !book.fixedLayout || book.spineCount < 2) return false;
  if (spreadMode === 1) return true;
  if (spreadMode === 2) return false;
  return isLandscape();
}

function reflowSpread() {
  if (!book || book.fixedLayout) return false;
  if (spreadMode === 1) return window.innerWidth >= 760;
  if (spreadMode === 2) return false;
  return window.innerWidth >= 1000 && window.innerWidth > window.innerHeight * 1.15;
}

function spreadStart(idx) {
  if (idx <= 0) return 0;
  if (spreadOffset === 0) return idx % 2 === 1 ? idx : idx - 1;
  if (idx === 1) return 1;
  return idx % 2 === 0 ? idx : idx - 1;
}

function displayedLastIdx() {
  if (!book) return 0;
  if (spreadActive() && currentIdx > 0) {
    return Math.min(book.spineCount - 1, spreadStart(currentIdx) + 1);
  }
  return currentIdx;
}

function overallProgress() {
  if (!book || book.spineCount === 0) return 0;
  if (book.fixedLayout) return (displayedLastIdx() + 1) / book.spineCount;
  return Math.min(1, (currentIdx + chapterProgress) / book.spineCount);
}

function isFinished() {
  if (!book) return false;
  if (book.fixedLayout) return displayedLastIdx() >= book.spineCount - 1;
  return currentIdx >= book.spineCount - 1 && chapterProgress >= 0.999;
}

function updatePageLabel() {
  if (!book) return;
  const count = book.spineCount;
  let text;
  if (book.fixedLayout) {
    const last = displayedLastIdx();
    if (spreadActive() && currentIdx > 0 && last > spreadStart(currentIdx)) {
      text = (spreadStart(currentIdx) + 1) + '–' + (last + 1) + ' / ' + count;
    } else {
      text = (currentIdx + 1) + ' / ' + count;
    }
  } else {
    const pageText = reflowSpread() && chapterPage + 1 < chapterPages
      ? (chapterPage + 1) + '–' + (chapterPage + 2)
      : String(chapterPage + 1);
    text = (currentIdx + 1) + '/' + count + '章 '
      + pageText + '/' + chapterPages + '頁 '
      + Math.round(overallProgress() * 100) + '%';
  }
  pageLabel.textContent = text;
  if (!seeking) seekBar.value = String(Math.round(overallProgress() * 1000));
}

function updateChrome() {
  const hasBook = !!book;
  emptyView.hidden = hasBook;
  readerRow.hidden = !hasBook;
  clockView.hidden = !hasBook;
  const bars = hasBook && menuVisible;
  topBar.hidden = !bars;
  bottomBar.hidden = !bars;
  if (hasBook) {
    titleView.textContent = book.title;
    document.title = book.title + ' — EPUBビューアー';
    $('spreadButton').textContent = spreadMode === 0 ? '見開き:自動'
      : spreadMode === 1 ? '見開き:常時' : '見開き:1ページ';
    $('spreadButton').hidden = false;
    $('shiftButton').hidden = !(book.fixedLayout && spreadActive());
    $('fontMinus').hidden = book.fixedLayout;
    $('fontPlus').hidden = book.fixedLayout;
    readerRow.classList.toggle('fixed', book.fixedLayout);
    updatePageLabel();
  } else {
    document.title = 'EPUBビューアー';
  }
}

function toggleMenu() {
  clearTimeout(hideMenuTimer);
  menuVisible = !menuVisible;
  updateChrome();
}

function hideMenu() {
  clearTimeout(hideMenuTimer);
  menuVisible = false;
  updateChrome();
}

function resetReaderZoom() {
  readerRow.style.transform = '';
  readerRow.style.transformOrigin = '50% 50%';
}

function notifySpreadMode() {
  try {
    frameLeft.contentWindow.postMessage(
      { __epubCommand: true, command: 'setSpreadMode', mode: spreadMode }, '*');
  } catch (e) {}
}
frameLeft.addEventListener('load', notifySpreadMode);

function loadInto(frame, idx, frac, anchor, align) {
  const params = new URLSearchParams({
    idx: String(idx),
    gen: String(loadGen),
    frac: String(frac),
    align,
  });
  if (anchor) params.set('anchor', anchor);
  const entryPath = book.spinePaths[idx];
  const encoded = entryPath.split('/').map(encodeURIComponent).join('/');
  // Tauriのカスタムプロトコルは macOS では epub://localhost/ になる
  frame.src = 'epub://localhost/' + encoded + '?' + params.toString();
}

function showSpine(idx, frac, anchor) {
  resetReaderZoom();
  if (!book || book.spineCount === 0) return;
  idx = Math.max(0, Math.min(book.spineCount - 1, idx));
  currentIdx = idx;
  currentFrac = frac;
  chapterPage = 0;
  chapterPages = 1;
  chapterProgress = book.fixedLayout ? 1 : 0;
  loadGen++;
  lastSpreadActive = spreadActive();

  if (spreadActive() && idx > 0) {
    const start = spreadStart(idx);
    currentIdx = start;
    const second = start + 1;
    frameRight.hidden = false;
    if (book.progression === 'rtl') {
      loadInto(frameRight, start, 0, null, 'left');
      if (second < book.spineCount) loadInto(frameLeft, second, 0, null, 'right');
      else frameLeft.src = 'about:blank';
    } else {
      loadInto(frameLeft, start, 0, null, 'right');
      if (second < book.spineCount) loadInto(frameRight, second, 0, null, 'left');
      else frameRight.src = 'about:blank';
    }
  } else {
    frameRight.hidden = true;
    frameRight.src = 'about:blank';
    loadInto(frameLeft, idx, frac, anchor, 'center');
  }
  updateChrome();
  saveProgress();
}

function saveProgress() {
  if (!book) return;
  window.epubApp.saveProgress({
    filePath: book.filePath,
    sourceName: book.sourceName,
    title: book.title,
    author: book.author,
    fixed: book.fixedLayout,
    idx: currentIdx,
    frac: currentFrac,
    progress: overallProgress(),
    finished: isFinished(),
    updated: Date.now(),
  });
}

async function openPath(filePath, resume) {
  const result = await window.epubApp.openBook(filePath);
  if (!result.ok) {
    toast('開けませんでした：' + result.error);
    return false;
  }
  book = result.book;
  spreadOffset = 0;
  menuVisible = true;
  const idx = resume && resume.idx != null ? resume.idx : book.resumeIdx;
  const frac = resume && resume.frac != null ? resume.frac : book.resumeFrac;
  showSpine(idx, frac, null);
  toast('真ん中クリックでメニュー');
  clearTimeout(hideMenuTimer);
  hideMenuTimer = setTimeout(hideMenu, 3000);
  return true;
}

async function chooseAndOpen() {
  const filePath = await window.epubApp.chooseEpub();
  if (filePath) openPath(filePath);
}

function jumpToSpine(idx, anchor) {
  showSpine(idx, 0, anchor || null);
}

function onPageInfo(gen, idx, page, pages, frac, progress) {
  if (!book || gen !== loadGen) return;
  if (book.fixedLayout) {
    if (idx !== currentIdx && idx !== spreadStart(currentIdx)) return;
    chapterPage = 0;
    chapterPages = 1;
    chapterProgress = 1;
  } else {
    if (idx !== currentIdx) return;
    chapterPage = page;
    chapterPages = Math.max(1, pages);
    currentFrac = frac;
    chapterProgress = progress;
  }
  updatePageLabel();
  saveProgress();
}

async function goNextBook() {
  if (!book) return;
  const result = await window.epubApp.nextBook(book.filePath);
  if (result.ok) {
    toast('次の本へ: ' + result.name.replace(/\.epub$/i, ''));
    openPath(result.filePath);
  } else if (result.reason === 'no-next') {
    toast('読み終わりました（次のEPUBはありません）');
  } else {
    toast('読み終わりました');
  }
}

function onEdge(dir) {
  if (!book) return;
  const next = dir === 'next';
  if (book.fixedLayout) {
    let target;
    if (spreadActive()) {
      const start = spreadStart(currentIdx);
      target = next ? (start === 0 ? 1 : start + 2) : (start <= 2 ? 0 : start - 2);
    } else {
      target = currentIdx + (next ? 1 : -1);
    }
    if (target < 0) { toast('最初のページです'); return; }
    if (target >= book.spineCount) { saveProgress(); goNextBook(); return; }
    showSpine(target, 0, null);
  } else {
    const target = currentIdx + (next ? 1 : -1);
    if (target < 0) { toast('最初の章です'); return; }
    if (target >= book.spineCount) { saveProgress(); goNextBook(); return; }
    showSpine(target, next ? 0 : 1.0, null);
  }
}

function stepPage(delta) {
  if (!book) return;
  if (book.fixedLayout) {
    onEdge(delta > 0 ? 'next' : 'prev');
  } else {
    frameLeft.contentWindow.postMessage(
      { __epubCommand: true, command: 'step', delta }, '*');
  }
}

function changeFont(delta) {
  fontScale = Math.max(70, Math.min(180, fontScale + delta));
  window.epubApp.saveSettings({ fontScale });
  toast('文字サイズ ' + fontScale + '%');
  if (book && !book.fixedLayout) showSpine(currentIdx, currentFrac, null);
}

// 本文iframeからの橋渡し
window.addEventListener('message', (event) => {
  const data = event.data;
  if (!data || !data.__epubBridge) return;
  const sourceFrame = event.source === frameLeft.contentWindow ? frameLeft
    : event.source === frameRight.contentWindow ? frameRight : null;
  const args = data.args || [];
  switch (data.type) {
    case 'pageInfo':
      onPageInfo(args[0], args[1], args[2], args[3], args[4] / 1000, args[5] / 1000);
      break;
    case 'tap':
      if (args[0] === 0) toggleMenu();
      break;
    case 'zoom': {
      // 見開きでも両ページ一緒に拡大する
      const scale = args[0];
      const rect = sourceFrame ? sourceFrame.getBoundingClientRect() : { left: 0, top: 0 };
      const rowRect = readerRow.getBoundingClientRect();
      readerRow.style.transformOrigin =
        (rect.left - rowRect.left + args[3]) + 'px ' + (rect.top - rowRect.top + args[4]) + 'px';
      readerRow.style.transform = scale === 1 && args[1] === 0 && args[2] === 0
        ? '' : 'translate(' + args[1] + 'px,' + args[2] + 'px) scale(' + scale + ')';
      break;
    }
    case 'edge':
      onEdge(args[0]);
      break;
    case 'link': {
      const href = args[0];
      if (/^https?:\/\//i.test(href)) {
        window.epubApp.openExternal(href);
      } else if (book) {
        // 本の中のリンクは該当章へ（パス解決はメイン側の目次情報ではなくURLから）
        handleBookLink(href, args[1]);
      }
      break;
    }
    default:
      break;
  }
});

function handleBookLink(href, fromPathname) {
  // fromPathname は epub://book/<entryPath> の pathname。
  // 相対リンクを解決して、メインに章番号を問い合わせる代わりに
  // ここでは book.toc の path と照合し、無ければ spine パス一覧で照合する。
  const hashIndex = href.indexOf('#');
  const anchor = hashIndex >= 0 ? decodeURIComponent(href.slice(hashIndex + 1)) : null;
  const pathPart = hashIndex >= 0 ? href.slice(0, hashIndex) : href;
  if (!pathPart) {
    // 同じ章内のアンカー
    showSpine(currentIdx, 0, anchor);
    return;
  }
  const fromDir = fromPathname.replace(/^\//, '').split('/').slice(0, -1).join('/');
  const parts = [];
  const joined = pathPart.startsWith('/') ? pathPart.slice(1)
    : (fromDir ? fromDir + '/' + decodeURIComponent(pathPart) : decodeURIComponent(pathPart));
  for (const segment of joined.split('/')) {
    if (segment === '' || segment === '.') continue;
    if (segment === '..') parts.pop();
    else parts.push(segment);
  }
  const entryPath = parts.join('/');
  const idx = (book.spinePaths || []).indexOf(entryPath);
  if (idx >= 0) jumpToSpine(idx, anchor);
}

// ---------- パネル（目次・履歴・本棚・情報） ----------
function closePanel() {
  $('panel').hidden = true;
}

function showPanel(title, buildBody, footButtons) {
  $('panelTitle').textContent = title;
  const body = $('panelBody');
  body.textContent = '';
  buildBody(body);
  const foot = $('panelFoot');
  foot.textContent = '';
  for (const spec of footButtons || []) {
    const button = document.createElement('button');
    button.textContent = spec.label;
    if (spec.primary) button.className = 'primary';
    button.addEventListener('click', spec.onClick);
    foot.appendChild(button);
  }
  $('panel').hidden = false;
}

function panelMessage(body, text) {
  const div = document.createElement('div');
  div.className = 'message';
  div.textContent = text;
  body.appendChild(div);
}

function panelItem(body, label, onClick, indent) {
  const button = document.createElement('button');
  button.className = 'item';
  button.textContent = label;
  if (indent) button.style.paddingLeft = (12 + indent * 22) + 'px';
  button.addEventListener('click', onClick);
  body.appendChild(button);
}

function showToc() {
  if (!book) return;
  if (!book.toc || book.toc.length === 0) {
    toast('目次がありません');
    return;
  }
  showPanel('目次', (body) => {
    for (const entry of book.toc) {
      panelItem(body, entry.label, () => {
        closePanel();
        jumpToSpine(entry.spineIdx, entry.anchor);
      }, entry.depth);
    }
  });
}

async function showHistory() {
  const initial = await window.epubApp.getInitial();
  const entries = initial.history.slice(0, 10);
  if (entries.length === 0) {
    toast('履歴はまだありません');
    return;
  }
  showPanel('履歴', (body) => {
    for (const entry of entries) {
      const mark = entry.finished ? '【読了】'
        : '【途中 ' + Math.round((entry.progress || 0) * 100) + '%】';
      panelItem(body, mark + entry.title, () => {
        closePanel();
        openPath(entry.filePath, entry.finished ? { idx: 0, frac: 0 } : { idx: entry.idx, frac: entry.frac });
      });
    }
  });
}

async function showShelf() {
  const shelf = await window.epubApp.listShelf();
  if (!shelf.folder) {
    showPanel('本棚', (body) => {
      panelMessage(body, 'EPUBを置いているフォルダを選ぶと、一覧から開けて、読み終わったら次のEPUBへ自動で進みます。');
    }, [
      { label: 'フォルダを選ぶ', primary: true, onClick: async () => {
        const folder = await window.epubApp.chooseShelfFolder();
        if (folder) showShelf();
      } },
    ]);
    return;
  }
  if (shelf.books.length === 0) {
    showPanel('本棚', (body) => {
      panelMessage(body, 'フォルダにEPUBが見つかりませんでした。\n' + shelf.folder);
    }, [
      { label: 'フォルダを選び直す', primary: true, onClick: async () => {
        const folder = await window.epubApp.chooseShelfFolder();
        if (folder) showShelf();
      } },
    ]);
    return;
  }
  showPanel('本棚（' + shelf.books.length + '冊）', (body) => {
    for (const item of shelf.books) {
      let label = item.relPath.replace(/\.epub$/i, '');
      const entry = shelf.history.find((h) => h.filePath === item.filePath);
      if (entry) {
        label = (entry.finished ? '【読了】'
          : '【途中 ' + Math.round((entry.progress || 0) * 100) + '%】') + label;
      }
      panelItem(body, label, () => {
        closePanel();
        openPath(item.filePath);
      });
    }
  }, [
    { label: 'フォルダ変更', onClick: async () => {
      const folder = await window.epubApp.chooseShelfFolder();
      if (folder) showShelf();
    } },
  ]);
}

function showInfo() {
  if (!book) return;
  const lines = [book.title];
  if (book.author) lines.push('著者：' + book.author);
  lines.push('形式：' + (book.fixedLayout ? '固定レイアウト' : '文字中心（リフロー）'));
  lines.push('開き方向：' + (book.progression === 'rtl' ? '右開き' : '左開き'));
  lines.push('章・ページ数：' + book.spineCount);
  lines.push('ファイル：' + book.filePath);
  lines.push('');
  lines.push('EPUBビューアー v' + appVersion + '（Mac版）');
  lines.push('ヨキワークス　joki-works.com');
  showPanel('本の情報', (body) => panelMessage(body, lines.join('\n')));
}

// ---------- 操作 ----------
$('closeMenu').addEventListener('click', hideMenu);
$('tocButton').addEventListener('click', showToc);
$('historyButton').addEventListener('click', showHistory);
$('openButton').addEventListener('click', chooseAndOpen);
$('shelfButton').addEventListener('click', showShelf);
$('fontMinus').addEventListener('click', () => changeFont(-10));
$('fontPlus').addEventListener('click', () => changeFont(10));
$('spreadButton').addEventListener('click', () => {
  spreadMode = (spreadMode + 1) % 3;
  window.epubApp.saveSettings({ spreadMode });
  if (book && book.fixedLayout) showSpine(currentIdx, currentFrac, null);
  else notifySpreadMode();
  updateChrome();
});
$('shiftButton').addEventListener('click', () => {
  if (!book) return;
  const start = spreadStart(currentIdx);
  if (start + 1 < book.spineCount) {
    spreadOffset = spreadOffset === 0 ? 1 : 0;
    showSpine(start + 1, 0, null);
  }
});
$('infoButton').addEventListener('click', showInfo);
$('emptyOpen').addEventListener('click', chooseAndOpen);
$('emptyHistory').addEventListener('click', showHistory);
$('emptyShelf').addEventListener('click', showShelf);
$('panelClose').addEventListener('click', closePanel);
$('panel').addEventListener('click', (event) => {
  if (event.target === $('panel')) closePanel();
});

seekBar.addEventListener('input', () => { seeking = true; });
seekBar.addEventListener('change', () => {
  seeking = false;
  if (!book || book.spineCount === 0) return;
  const idx = Math.round((seekBar.value / 1000) * (book.spineCount - 1));
  showSpine(idx, 0, null);
});

// ウインドウの形が変わって見開きの要否が変わったら表示し直す
window.addEventListener('resize', () => {
  clearTimeout(resizeTimer);
  resizeTimer = setTimeout(() => {
    if (book && spreadActive() !== lastSpreadActive) {
      showSpine(currentIdx, currentFrac, null);
    }
  }, 200);
});

// 親画面側のキー操作（本文iframeにフォーカスが無いとき）
document.addEventListener('keydown', (event) => {
  if (event.metaKey || event.ctrlKey || event.altKey) return;
  if (!$('panel').hidden) {
    if (event.key === 'Escape') closePanel();
    return;
  }
  if (!book) return;
  const rtl = book.progression === 'rtl';
  switch (event.key) {
    case 'ArrowRight': stepPage(rtl ? -1 : 1); break;
    case 'ArrowLeft': stepPage(rtl ? 1 : -1); break;
    case 'ArrowDown':
    case 'PageDown': stepPage(1); break;
    case 'ArrowUp':
    case 'PageUp': stepPage(-1); break;
    case ' ': stepPage(event.shiftKey ? -1 : 1); break;
    case 'Escape':
    case 'm':
    case 'M': toggleMenu(); break;
    default: return;
  }
  event.preventDefault();
});

// ドラッグ＆ドロップ（Tauriのネイティブイベント、tauri-bridge.js経由）
window.__epubDropHandler = (type, paths) => {
  if (type === 'enter' || type === 'over') {
    $('dropHint').hidden = false;
  } else if (type === 'leave') {
    $('dropHint').hidden = true;
  } else if (type === 'drop') {
    $('dropHint').hidden = true;
    const filePath = (paths || []).find((p) => /\.epub$/i.test(p)) || (paths || [])[0];
    if (filePath) openPath(filePath);
  }
};

// メニュー・Finderからの指示
window.epubApp.onOpenFile((filePath) => openPath(filePath));
window.epubApp.onMenuAction((action) => {
  switch (action) {
    case 'open': chooseAndOpen(); break;
    case 'choose-shelf':
      window.epubApp.chooseShelfFolder().then((folder) => { if (folder) showShelf(); });
      break;
    case 'toggle-menu': if (book) toggleMenu(); break;
    case 'font-plus': changeFont(10); break;
    case 'font-minus': changeFont(-10); break;
    case 'spread': $('spreadButton').click(); break;
    case 'shift': $('shiftButton').click(); break;
    case 'next': stepPage(1); break;
    case 'prev': stepPage(-1); break;
    case 'toc': showToc(); break;
    case 'history': showHistory(); break;
    case 'shelf': showShelf(); break;
    default: break;
  }
});

// 起動時: 前回の続き、または渡されたファイル
(async () => {
  const initial = await window.epubApp.getInitial();
  fontScale = initial.fontScale;
  spreadMode = initial.spreadMode;
  appVersion = initial.version;
  updateChrome();
  window.epubApp.ready();
  if (!initial.pendingOpenPath && initial.last && initial.last.filePath) {
    const ok = await openPath(initial.last.filePath, { idx: initial.last.idx, frac: initial.last.frac });
    if (!ok) {
      book = null;
      updateChrome();
    }
  }
})();
