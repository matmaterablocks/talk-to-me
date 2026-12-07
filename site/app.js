// Fake "GET" button: pretends to download, then admits the truth.
(function () {
  const bg = document.createElement('div');
  bg.className = 'modal-bg';
  bg.innerHTML = '<div class="modal" role="dialog" aria-modal="true"></div>';
  document.body.appendChild(bg);
  const box = bg.querySelector('.modal');

  function close() { bg.classList.remove('open'); }
  bg.addEventListener('click', (e) => { if (e.target === bg) close(); });

  document.querySelectorAll('[data-get]').forEach((btn) => {
    btn.addEventListener('click', (e) => {
      e.preventDefault();
      const app = btn.dataset.get;
      const punch = btn.dataset.punch || 'This app does not exist. You have saved $0.00.';
      box.innerHTML = '<div class="spinner"></div><h3>Installing ' + app + '…</h3><p>Checking device compatibility…</p>';
      bg.classList.add('open');
      setTimeout(() => {
        box.innerHTML =
          '<h3>Good news!</h3><p>' + punch + '</p>' +
          '<p style="font-size:13px;color:#6e6e73">This is a parody. No app was installed, no money was charged, and no feet were weighed.</p>' +
          '<button class="done">Done</button>';
        box.querySelector('.done').addEventListener('click', close);
      }, 1600);
    });
  });
})();
