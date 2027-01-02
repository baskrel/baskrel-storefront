async function post(step, data) {
  const response = await fetch(`/account/passkey/${step}`, {
    method: "POST",
    headers: {"Content-Type": "application/json"},
    body: JSON.stringify(data),
  });
  if (!response.ok) throw new Error();
  return response;
}

document.querySelector("[data-passkey]").addEventListener("click", async event => {
  const status = document.querySelector("#passkey-status");
  try {
    if (event.currentTarget.dataset.passkey === "enroll") {
      const options = await (await post("enroll", {})).json();
      const publicKey = PublicKeyCredential.parseCreationOptionsFromJSON(options.publicKey);
      await post("save", await navigator.credentials.create({publicKey}));
      status.textContent = "Passkey saved.";
    } else {
      const email = document.querySelector("[name=email]").value;
      const options = await (await post("login", {email})).json();
      const publicKey = PublicKeyCredential.parseRequestOptionsFromJSON(options.publicKey);
      await post("finish", await navigator.credentials.get({publicKey}));
      location.assign("/account");
    }
  } catch {
    status.textContent = "Passkey unavailable. Check your sign-in name or ask staff for help.";
  }
});

for (const button of document.querySelectorAll("[data-scope]")) {
  button.addEventListener("click", async () => {
    try {
      const {scope, revision} = button.dataset;
      const options = await (await post("assistant", {scope, revision})).json();
      const publicKey = PublicKeyCredential.parseRequestOptionsFromJSON(options.publicKey);
      await post("approve", await navigator.credentials.get({publicKey}));
      location.reload();
    } catch {
      document.querySelector("#passkey-status").textContent = "Could not connect. Check your passkey and reload this page.";
    }
  });
}
