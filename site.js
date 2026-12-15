(() => {
  const button = document.querySelector("#copy");
  const digest = document.querySelector("#digest");
  const status = document.querySelector("#copy-status");
  if (!button || !digest || !status || !navigator.clipboard?.writeText) return;
  button.hidden = false;
  button.addEventListener("click", async () => {
    try {
      await navigator.clipboard.writeText(digest.textContent.trim());
      status.textContent = "Checksum copied.";
    } catch {
      status.textContent = "Select the checksum to copy it.";
    }
  });
})();
