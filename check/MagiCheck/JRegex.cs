using System.Text;
using System.Text.RegularExpressions;

namespace MagiCheck
{
    /// <summary>
    /// Compiles a pattern written for java.util.regex with the same meaning in .NET. The pattern strings are
    /// copied from the Java sources unchanged; only the classes whose range differs are rewritten:
    /// Java \d, \s, \S, \D are ASCII-only, .NET's are Unicode-wide (\d would match Devanagari digits).
    /// \uXXXX escapes, lookbehind, lookahead and backreferences mean the same in both.
    /// </summary>
    internal static class JRegex
    {
        private const string Space = @" \t\n\x0B\f\r";

        public static Regex P(string java)
        {
            return new Regex(Convert(java), RegexOptions.CultureInvariant);
        }

        internal static string Convert(string java)
        {
            var sb = new StringBuilder(java.Length + 16);
            bool inClass = false;
            for (int i = 0; i < java.Length; i++)
            {
                char c = java[i];
                if (c == '\\' && i + 1 < java.Length)
                {
                    char n = java[i + 1];
                    i++;
                    switch (n)
                    {
                        case 'd': sb.Append(inClass ? "0-9" : "[0-9]"); break;
                        case 's': sb.Append(inClass ? Space : "[" + Space + "]"); break;
                        case 'D':
                            if (inClass) throw new System.ArgumentException("\\D in a class: " + java);
                            sb.Append("[^0-9]"); break;
                        case 'S':
                            if (inClass) throw new System.ArgumentException("\\S in a class: " + java);
                            sb.Append("[^" + Space + "]"); break;
                        case 'w': case 'W': case 'b': case 'B':
                            throw new System.ArgumentException("unported escape \\" + n + ": " + java);
                        default: sb.Append('\\').Append(n); break;
                    }
                    continue;
                }
                if (c == '[' && !inClass) inClass = true;
                else if (c == ']' && inClass) inClass = false;
                sb.Append(c);
            }
            return sb.ToString();
        }

        /// <summary>String.trim() as Java does it: only characters up to U+0020 (an ideographic space stays).</summary>
        public static string Trim(string s)
        {
            int a = 0, b = s.Length;
            while (a < b && s[a] <= ' ') a++;
            while (b > a && s[b - 1] <= ' ') b--;
            return s.Substring(a, b - a);
        }

        /// <summary>String.trim().isEmpty()</summary>
        public static bool Blank(string s) => Trim(s).Length == 0;

        /// <summary>java.util.regex.Pattern.quote</summary>
        public static string Quote(string s) => Regex.Escape(s);

        /// <summary>String.split(regex) as Java does it: trailing empty strings removed.</summary>
        public static string[] Split(string s, Regex r)
        {
            var parts = new System.Collections.Generic.List<string>(r.Split(s));
            // Java (8+): a zero-width match at the very start gives no leading empty string
            if (parts.Count > 1 && parts[0].Length == 0 && r.Match(s) is Match m && m.Success && m.Index == 0 && m.Length == 0) parts.RemoveAt(0);
            while (parts.Count > 0 && parts[parts.Count - 1].Length == 0) parts.RemoveAt(parts.Count - 1);
            if (parts.Count == 0 && s.Length == 0) parts.Add("");
            return parts.ToArray();
        }
    }
}
