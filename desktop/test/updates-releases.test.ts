/** Which kind of install, which manifest, and which release of the list. */
import fc from "fast-check";
import { describe, expect, it } from "vitest";
import {
  appImageRun,
  choose,
  DEB_RESOURCES,
  type InstallFacts,
  installKind,
  manifestFor,
  type Release,
  relaunchEnv,
  releasesFrom,
  versionOf,
} from "../src/updates/releases.ts";
import { observeInstall } from "../src/updates/updater.ts";
import { compareVersions } from "../src/version.ts";

const MANIFEST = "latest-linux.yml";

const release = (tag: string, extra: Partial<Release> = {}): Release => ({
  tag,
  draft: false,
  prerelease: tag.includes("-"),
  assets: [`Kanz-${tag.slice(1)}-x86_64.AppImage`, MANIFEST],
  body: "",
  publishedAt: null,
  ...extra,
});

const pick = (running: string, tags: (string | Release)[]) =>
  choose(
    tags.map((tag) => (typeof tag === "string" ? release(tag) : tag)),
    { running, manifest: MANIFEST },
  )?.version ?? null;

describe("which kind of install", () => {
  const facts: InstallFacts = {
    packaged: true,
    appImage: undefined,
    appImageFolderWritable: false,
    appImageRun: "mounted",
    resources: "/tmp/.mount_MoreCoXYZ/resources",
    debVersion: null,
    pkexec: true,
    version: "0.2.0",
  };

  it("follows the design's table, row by row", () => {
    const rows: [Partial<InstallFacts>, string][] = [
      [{ packaged: false, appImage: "/home/u/Kanz.AppImage" }, "unsupported"],
      [{ appImage: "/home/u/Apps/Kanz.AppImage", appImageFolderWritable: true }, "appimage"],
      [{ appImage: "/opt/Kanz.AppImage", appImageFolderWritable: false }, "unsupported"],
      [{ appImage: "Kanz.AppImage", appImageFolderWritable: true }, "unsupported"],
      [
        {
          appImage: "/home/u/Kanz.AppImage",
          appImageFolderWritable: true,
          appImageRun: "extracted",
        },
        "appimage",
      ],
      [
        {
          appImage: "/home/u/Kanz.AppImage",
          appImageFolderWritable: true,
          appImageRun: "unknown",
        },
        "unsupported",
      ],
      [{ resources: DEB_RESOURCES, debVersion: "0.2.0" }, "deb"],
      [{ resources: DEB_RESOURCES, debVersion: "0.2.0", pkexec: false }, "unsupported"],
      [{ resources: DEB_RESOURCES, debVersion: "0.1.1" }, "unsupported"],
      [{ resources: DEB_RESOURCES, debVersion: null }, "unsupported"],
      // An extracted AppImage run from its AppRun: no $APPIMAGE.
      [{}, "unsupported"],
    ];
    for (const [given, kind] of rows) {
      expect(installKind({ ...facts, ...given }).kind, JSON.stringify(given)).toBe(kind);
    }
  });

  it("says why it cannot update", () => {
    expect(installKind({ ...facts, appImage: "/opt/Kanz.AppImage" })).toEqual({
      kind: "unsupported",
      reason: "the AppImage's folder is read-only",
    });
    expect(
      installKind({ ...facts, resources: DEB_RESOURCES, debVersion: "0.2.0", pkexec: false }),
    ).toEqual({ kind: "unsupported", reason: "pkexec is not installed" });
    const appImage = "/home/u/Apps/Kanz-0.2.0-x86_64.AppImage";
    expect(installKind({ ...facts, appImage, appImageFolderWritable: true })).toEqual({
      kind: "appimage",
      file: appImage,
      extracted: false,
    });
  });

  it("says whether the AppImage was run unpacked, which decides how the new one starts", () => {
    const appImage = "/home/u/Apps/Kanz-0.2.0-x86_64.AppImage";
    const given = { ...facts, appImage, appImageFolderWritable: true };
    expect(installKind({ ...given, appImageRun: "mounted" })).toEqual({
      kind: "appimage",
      file: appImage,
      extracted: false,
    });
    expect(installKind({ ...given, appImageRun: "extracted" })).toEqual({
      kind: "appimage",
      file: appImage,
      extracted: true,
    });
    expect(installKind({ ...given, appImageRun: "unknown" })).toEqual({
      kind: "unsupported",
      reason: "it is not clear whether this AppImage was mounted or unpacked",
    });
    // A read-only folder is the first reason, whichever way it was started.
    expect(
      installKind({ ...given, appImageFolderWritable: false, appImageRun: "unknown" }),
    ).toEqual({
      kind: "unsupported",
      reason: "the AppImage's folder is read-only",
    });
  });

  it("reads a prerelease's .deb version, which fpm writes with a ~", () => {
    const before = { ...facts, version: "0.2.0-rc.1", resources: DEB_RESOURCES };
    expect(installKind({ ...before, debVersion: "0.2.0~rc.1" }).kind).toBe("deb");
  });
});

const HASH = "0123456789abcdef0123456789abcdef";

describe("how the AppImage's runtime started the app", () => {
  const unpacked = `/tmp/appimage_extracted_${HASH}`;

  it("tells a mount from an unpacked image by what the runtime sets", () => {
    const rows: [Record<string, string>, string, string][] = [
      // A mount, as the runtime makes it.
      [{ APPDIR: "/tmp/.mount_MoreCoXYZ123" }, "/tmp/.mount_MoreCoXYZ123/resources", "mounted"],
      [{}, "/opt/Kanz/resources", "mounted"],
      // --appimage-extract-and-run (or APPIMAGE_EXTRACT_AND_RUN=1): $TMPDIR, else /tmp.
      [{ APPDIR: unpacked }, `${unpacked}/resources`, "extracted"],
      [{ APPDIR: unpacked, APPIMAGE_EXTRACT_AND_RUN: "1" }, `${unpacked}/resources`, "extracted"],
      [
        { APPDIR: `/var/tmp/u/appimage_extracted_${HASH}`, TMPDIR: "/var/tmp/u" },
        `/var/tmp/u/appimage_extracted_${HASH}/resources`,
        "extracted",
      ],
      // Named like an unpacked image, but not what the runtime makes: not guessed at.
      [{ APPDIR: unpacked, TMPDIR: "/var/tmp" }, `${unpacked}/resources`, "unknown"],
      [
        { APPDIR: `/home/u/appimage_extracted_${HASH}` },
        `/home/u/appimage_extracted_${HASH}/resources`,
        "unknown",
      ],
      [
        { APPDIR: "/tmp/appimage_extracted_abc" },
        "/tmp/appimage_extracted_abc/resources",
        "unknown",
      ],
      [{ APPDIR: `${unpacked}/x` }, `${unpacked}/x/resources`, "unknown"],
      // The folder is not where this app's resources are: another AppImage's variables, inherited.
      [{ APPDIR: unpacked }, "/opt/Kanz/resources", "unknown"],
      [{ APPDIR: unpacked }, `${unpacked}2/resources`, "unknown"],
    ];
    for (const [env, resources, run] of rows) {
      expect(appImageRun(env, resources), JSON.stringify(env)).toBe(run);
    }
  });

  it("is extracted exactly when $APPDIR is the runtime's folder under $TMPDIR, whatever that is", () => {
    const folder = fc.stringMatching(/^\/[a-z0-9._-]+(\/[a-z0-9._-]+){0,3}$/);
    const hash = fc.stringMatching(/^[0-9a-f]{32}$/);
    fc.assert(
      fc.property(folder, hash, (tmp, md5) => {
        const appDir = `${tmp}/appimage_extracted_${md5}`;
        const env = { APPDIR: appDir, TMPDIR: tmp };
        expect(appImageRun(env, `${appDir}/resources`)).toBe("extracted");
        // The same folder, with another $TMPDIR in the environment: not what the runtime made.
        expect(appImageRun({ ...env, TMPDIR: `${tmp}/other` }, `${appDir}/resources`)).toBe(
          "unknown",
        );
      }),
    );
  });

  it("is never extracted for a mount, whatever follows its name", () => {
    fc.assert(
      fc.property(fc.stringMatching(/^[A-Za-z0-9]{0,24}$/), (suffix) => {
        const appDir = `/tmp/.mount_${suffix}`;
        expect(appImageRun({ APPDIR: appDir }, `${appDir}/resources`)).toBe("mounted");
      }),
    );
  });

  it("is what the shell observes of itself", () => {
    const observed = (env: Record<string, string>, resources: string) =>
      observeInstall({ env, packaged: true, resources, version: "0.2.0" }).appImageRun;
    expect(
      observed({ APPIMAGE: "/tmp/a.AppImage", APPDIR: unpacked }, `${unpacked}/resources`),
    ).toBe("extracted");
    expect(
      observed({ APPIMAGE: "/tmp/a.AppImage", APPDIR: "/tmp/.mount_x" }, "/tmp/.mount_x/resources"),
    ).toBe("mounted");
  });

  it("asks the new AppImage to start unpacked only when this one did", () => {
    const file = "/home/u/Apps/Kanz-0.2.0-x86_64.AppImage";
    expect(relaunchEnv({ kind: "appimage", file, extracted: true })).toEqual({
      APPIMAGE_EXTRACT_AND_RUN: "1",
    });
    expect(relaunchEnv({ kind: "appimage", file, extracted: false })).toEqual({});
    expect(relaunchEnv({ kind: "deb" })).toEqual({});
    expect(relaunchEnv({ kind: "unsupported", reason: "x" })).toEqual({});
  });
});

describe("the manifest", () => {
  it("is electron-updater's name for the architecture", () => {
    expect(manifestFor("x64")).toBe("latest-linux.yml");
    expect(manifestFor("arm64")).toBeNull();
  });
});

describe("the release list", () => {
  it("reads GitHub's answer and leaves out what is not a release", () => {
    const body = [
      {
        tag_name: "v0.2.0",
        draft: false,
        prerelease: false,
        assets: [{ name: MANIFEST }, {}],
        body: "### Features\n\n- one",
        published_at: "2026-12-19T03:43:00Z",
      },
      { tag_name: 7, assets: [] },
      null,
      { tag_name: "v0.1.0" },
      {
        tag_name: "0.3.0-nightly.20261220",
        prerelease: true,
        assets: [{ name: 1 }],
        body: null,
        published_at: "yesterday",
      },
    ];
    expect(releasesFrom(body)).toEqual([
      {
        tag: "v0.2.0",
        draft: false,
        prerelease: false,
        assets: [MANIFEST],
        body: "### Features\n\n- one",
        publishedAt: "2026-12-19T03:43:00Z",
      },
      {
        tag: "0.3.0-nightly.20261220",
        draft: false,
        prerelease: true,
        assets: [],
        body: "",
        publishedAt: null,
      },
    ]);
    expect(() => releasesFrom({ message: "API rate limit exceeded" })).toThrow("not a list");
  });

  it("takes the tags of releases, and nothing else", () => {
    expect(versionOf("v0.2.0")).toBe("0.2.0");
    expect(versionOf("v10.20.30")).toBe("10.20.30");
    for (const tag of [
      "latest",
      "0.2.0",
      "v1",
      "v1.2",
      "vv1.2.3",
      "v01.2.3",
      "v0.3.0-rc.1",
      "v1.2.3+build",
      " v1.2.3",
      "",
    ]) {
      expect(versionOf(tag), tag).toBeNull();
    }
  });
});

describe("which release is offered", () => {
  it("is the highest one, whatever the order of the list", () => {
    expect(pick("0.2.0", ["v0.2.1", "v0.10.0", "v0.9.0", "v0.2.0"])).toBe("0.10.0");
  });

  it("is chosen with its notes", () => {
    const releases = [
      release("v0.8.0", { body: "- new\r\n- more\r\n", publishedAt: "2026-12-19T03:43:00Z" }),
      release("v0.7.0", { body: "- old" }),
    ];
    expect(choose(releases, { running: "0.7.0", manifest: MANIFEST })).toEqual({
      tag: "v0.8.0",
      version: "0.8.0",
      notes: "- new\n- more",
      publishedAt: "2026-12-19T03:43:00Z",
    });
  });

  it("is never a draft, what comes before a release, or one without a manifest", () => {
    const noManifest = release("v0.2.2", { assets: ["Kanz-0.2.2-x86_64.AppImage"] });
    expect(pick("0.1.1", [release("v0.2.3", { draft: true }), noManifest])).toBeNull();
    expect(pick("0.2.0", ["v0.3.0-rc.1", release("v0.2.2", { prerelease: true })])).toBeNull();
    expect(pick("0.1.0", [release("v0.1.1", { assets: [] }), "v0.2.0"])).toBe("0.2.0");
  });

  it("is never the running version or a lower one", () => {
    expect(pick("0.2.0", ["v0.2.0", "v0.1.1"])).toBeNull();
    expect(pick("0.3.0-rc.1", ["v0.2.0"])).toBeNull();
    expect(pick("0.3.0-rc.1", ["v0.3.0"])).toBe("0.3.0");
  });
});

const versions = fc
  .tuple(fc.nat(3), fc.nat(3), fc.nat(12))
  .map(([major, minor, patch]) => `${major}.${minor}.${patch}`);

describe("which release is offered, for any list", () => {
  it("is the highest allowed version, if it is above the running one", () => {
    const list = fc.array(
      fc.record({
        tag: versions.map((version) => `v${version}`),
        draft: fc.boolean(),
        prerelease: fc.boolean(),
        assets: fc.constantFrom([MANIFEST], []),
        body: fc.constant(""),
        publishedAt: fc.constant(null),
      }),
      { maxLength: 12 },
    );
    fc.assert(
      fc.property(versions, list, (running, releases) => {
        const choice = choose(releases, { running, manifest: MANIFEST });
        const highest = releases
          .filter((each) => !each.draft && !each.prerelease && each.assets.length > 0)
          .map((each) => each.tag.slice(1))
          .sort(compareVersions)
          .at(-1);
        const wanted = highest !== undefined && compareVersions(highest, running) > 0;
        expect(choice?.version ?? null).toBe(wanted ? highest : null);
      }),
    );
  });
});
