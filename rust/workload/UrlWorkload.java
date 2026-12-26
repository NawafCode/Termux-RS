import com.termux.shared.termux.data.TermuxUrlUtils;

/**
 * Runs the "Select URL" action of the terminal on a full transcript, which is
 * what TermuxTerminalViewClient.showUrlSelection() does on the UI thread.
 */
public class UrlWorkload {

    private static String transcript(int lines) {
        String[] samples = {
            "drwxr-xr-x  4 u0_a217 u0_a217  4096 Dec 22 17:46 storage",
            "Get:%d https://packages.example.com/apt/termux-main stable/main aarch64 Packages [%d kB]",
            "remote: Compressing objects: 100%% (%d/%d), done.",
            "~/projects $ git clone https://git.example.com/team/repo-%d.git && cd repo-%d",
            "[%d] تم التنزيل من https://example.com/ملف?id=%d بنجاح",
            "GET /index.html HTTP/1.1\" 200 %d \"http://user:pw@192.0.2.10:8080/a/b#frag\" %d",
            "error[E0308]: mismatched types --> src/main.rs:%d:%d expected `u32`, found `i64`",
            "",
        };
        StringBuilder text = new StringBuilder();
        for (int i = 0; i < lines; i++) {
            text.append(String.format(samples[i % samples.length], i, i % 977)).append('\n');
        }
        return text.toString();
    }

    public static void main(String[] args) {
        String text = transcript(2000);
        long found = 0;
        for (int i = 0; i < 150; i++) found += TermuxUrlUtils.extractUrls(text).size();
        System.out.println(found);
    }
}
