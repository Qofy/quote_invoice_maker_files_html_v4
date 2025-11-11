// frontend/app.js
const Auth = {
	token: () => localStorage.getItem("token"),
	set: (t) => localStorage.setItem("token", t),
	clear: () => localStorage.removeItem("token"),
};

async function Api(path, { method = "GET", body, headers = {} } = {}) {
	const h = {
		...(Auth.token() ? { Authorization: "Bearer " + Auth.token() } : {}),
		...(body ? { "Content-Type": "application/json" } : {}),
		...headers,
	};
	const res = await fetch(path, {
		method,
		headers: h,
		body: body ? JSON.stringify(body) : undefined,
	});
	if (res.status === 401 || res.status === 403) {
		Auth.clear();
		if (!location.pathname.endsWith("/login.html")) {
			location.href = "/static/login.html";
		}
		throw new Error("Unauthorized");
	}
	if (!res.ok) {
		let msg = "";
		try {
			msg = await res.text();
		} catch {}
		throw new Error(msg || res.statusText);
	}
	const ct = res.headers.get("content-type") || "";
	return ct.includes("application/json") ? res.json() : res.text();
}
