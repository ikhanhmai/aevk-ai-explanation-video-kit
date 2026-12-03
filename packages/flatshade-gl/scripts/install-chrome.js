// Downloads the pinned Chrome for Testing build into the cache directory. The browser is
// downloaded from Google at setup time and is never redistributed with this package.
import { install, Browser } from "@puppeteer/browsers";
import { chromeBuildId, browsersDir } from "../src/browser-launch.js";

const path = await install({ browser: Browser.CHROME, buildId: chromeBuildId(), cacheDir: browsersDir() });
console.log(`Chrome for Testing ${chromeBuildId()} is at ${path.executablePath}`);
