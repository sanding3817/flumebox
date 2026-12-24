import { detectAccountInDocument } from "../shared/account_detector";

chrome.runtime.onMessage.addListener((msg, _sender, sendResponse) => {
  if (msg?.type === "DETECT_ACCOUNT") {
    try {
      const account = detectAccountInDocument(window.location.href, document);
      sendResponse(account);
    } catch {
      sendResponse(null);
    }
    return false;
  }
  return false;
});
