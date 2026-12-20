// node --experimental-strip-types --test scripts/manager.test.mjs
import assert from "node:assert/strict";
import test from "node:test";
import { bookmarkAddress, clearSiteHost, downloadCategory, matchesQuery, webSite } from "../src/managerUtils.ts";

test("manager search matches words across fields in either order", () => {
  assert.ok(matchesQuery("  Camera   EXAMPLE ", "https://example.org", "Camera", "Allowed"));
  assert.ok(matchesQuery("  ", "example.org"));
  assert.equal(matchesQuery("camera blocked", "example.org", "Camera", "Allowed"), false);
});

test("password editor keeps scheme and port, and drops paths and query strings", () => {
  assert.equal(webSite("HTTP://Example.org:8000/login?a=1")?.origin, "http://example.org:8000");
  assert.equal(webSite("example.org/login")?.origin, "https://example.org");
  assert.equal(webSite("localhost:8080")?.origin, "https://localhost:8080");
  for (const value of ["", "file:///foo", "ftp://example.org", "user@example.org", "not a host"]) {
    assert.equal(webSite(value), null);
  }
});

test("site reset preview normalizes the host and excludes IPs like the native API", () => {
  assert.equal(clearSiteHost("https://Sub.Example.org:8443/a"), "sub.example.org");
  assert.equal(clearSiteHost("localhost:1234"), "localhost");
  for (const address of ["127.0.0.1", "http://[::1]", "0x7f000001", "https://127.1/path"]) {
    assert.equal(clearSiteHost(address), null);
  }
});

test("bookmark validation keeps supported addresses and rejects malformed entries", () => {
  assert.equal(bookmarkAddress(" https://Example.org "), "https://example.org/");
  assert.equal(bookmarkAddress("mirage://history"), "mirage://history");
  assert.equal(bookmarkAddress("file:///C:/report.pdf"), "file:///C:/report.pdf");
  for (const address of ["", "example.org", "data:text/plain,plain", "javascript: "]) {
    assert.equal(bookmarkAddress(address), null);
  }
});

test("bookmarklet size is checked in UTF-8 bytes and preserves the original text", () => {
  const script = "JavaScript:" + "é".repeat(128 * 1024);
  assert.equal(bookmarkAddress(script), script);
  assert.equal(bookmarkAddress(script + "x"), null);
});

test("paused and in-progress transfers stay out of removable download history", () => {
  for (const state of ["paused", "inProgress"]) assert.equal(downloadCategory(state), "Active");
  for (const state of ["failed", "interrupted", "canceled"]) assert.equal(downloadCategory(state), "Unfinished");
  assert.equal(downloadCategory("completed"), "Completed");
});
