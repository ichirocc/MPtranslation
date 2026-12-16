using System.Runtime.InteropServices;
using System.Text;
using MagiCheck;

namespace MagiTranslator.Win;

/// <summary>
/// The core's validate callback: MagiTranslator's translation checks (check/MagiCheck) for ja &lt;-&gt; ne.
/// Called on the core's translation thread; never throws back into native code.
/// </summary>
internal static class TranslationCheck
{
    // Kept in a static field: the native side holds only the function pointer.
    public static readonly NativeMethods.ValidateCallback Callback = Validate;

    private static int Validate(IntPtr srcPtr, IntPtr srcLangPtr, IntPtr outPtr, IntPtr dstLangPtr, IntPtr buf, int bufSize, IntPtr userData)
    {
        try
        {
            string src = Marshal.PtrToStringUTF8(srcPtr) ?? "";
            string srcLang = Marshal.PtrToStringUTF8(srcLangPtr) ?? "";
            string output = Marshal.PtrToStringUTF8(outPtr) ?? "";
            string dstLang = Marshal.PtrToStringUTF8(dstLangPtr) ?? "";
            int score = TranslationValidator.Score(src, srcLang, output, dstLang, out var issues);
            if (buf != IntPtr.Zero && bufSize > 0)
            {
                byte[] kinds = Encoding.ASCII.GetBytes(TranslationValidator.HardKinds(issues));
                int n = Math.Min(kinds.Length, bufSize - 1);
                Marshal.Copy(kinds, 0, buf, n);
                Marshal.WriteByte(buf, n, 0);
            }
            return score;
        }
        catch (Exception ex)
        {
            AppSettings.Log("translation check failed: " + ex.GetType().Name);
            return -1;
        }
    }

    /// <summary>"check_meaning:NEGATION_LOST,NUMBER_LOST" -> what the reader should look at, in Japanese.</summary>
    public static string Label(string status)
    {
        string kinds = status.Length > "check_meaning:".Length ? status.Substring("check_meaning:".Length) : "";
        var what = new List<string>();
        foreach (string k in kinds.Split(',', StringSplitOptions.RemoveEmptyEntries))
        {
            string w = k switch
            {
                "NEGATION_LOST" => "否定",                                  // 否定
                "NUMBER_LOST" => "数字",                                     // 数字
                "QUESTION_WORD_LOST" or "WH_LOST" => "疑問詞",           // 疑問詞
                "CURRENCY_MISMATCH" => "通貨",                               // 通貨
                "PLACE_MISSING" or "PLACE_ADDED" => "地名",                  // 地名
                "PAST_LOST" => "時制",                                       // 時制
                "REQUEST_LOST" or "OBLIGATION_LOST" => "依頼・義務", // 依頼・義務
                "PERSON_REVERSED" => "誰がするか",               // 誰がするか
                "ANTONYM_SWAPPED" => "反対の語",                     // 反対の語
                "EMPTY" or "REPETITION" or "UNTRANSLATED_SOURCE_SCRIPT" => "訳文の形", // 訳文の形
                _ => "意味",                                                 // 意味
            };
            if (!what.Contains(w)) what.Add(w);
        }
        if (what.Count == 0) what.Add("意味");
        // ⚠ 訳文の「…」を確認してください
        return "⚠ 訳文の「" + string.Join("・", what) + "」を確認してください";
    }
}
