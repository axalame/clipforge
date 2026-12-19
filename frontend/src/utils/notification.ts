type NotifyType = "success" | "warning" | "error" | "info";

interface NaiveNotifyApi {
  [key: string]:
    | ((opts: {
        title: string;
        content?: string;
        duration: number;
        keepAliveOnHover: boolean;
      }) => void)
    | undefined;
}

interface NaiveMessageApi {
  [key: string]: ((msg: string) => void) | undefined;
}

interface NotifyWindow {
  $notification?: NaiveNotifyApi;
  $message?: NaiveMessageApi;
}

export function showAppNotification(type: NotifyType, title: string, content?: string) {
  const win = window as unknown as NotifyWindow;
  const n = win.$notification;
  if (n?.[type]) {
    n[type]({
      title,
      content,
      duration: 4500,
      keepAliveOnHover: true,
    });
  } else {
    const m = win.$message;
    if (m?.[type]) {
      m[type](`${title}${content ? `: ${content}` : ""}`);
    }
  }

  // Windows Native Toast notification (via Web Notification API in WebView2)
  try {
    if (typeof window !== "undefined" && "Notification" in window) {
      if (Notification.permission === "granted") {
        new Notification(title, { body: content, icon: "/favicon.ico" });
      } else if (Notification.permission !== "denied") {
        Notification.requestPermission().then((permission) => {
          if (permission === "granted") {
            new Notification(title, { body: content, icon: "/favicon.ico" });
          }
        });
      }
    }
  } catch {
    // Graceful fallback if platform restricts Notifications
  }
}
