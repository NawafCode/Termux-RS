package reference;

import java.io.BufferedReader;
import java.io.IOException;
import java.io.StringReader;
import java.util.ArrayList;
import java.util.List;
import java.util.regex.Matcher;
import java.util.regex.Pattern;

/** {@code AndroidUtils.getSystemProperties()} before the port to Rust. Do not change it. */
public final class SystemPropertiesReference {

    /** Get each key and its value from the output of {@code getprop}. */
    public static String[] parse(String output) throws IOException {
        List<String> systemProperties = new ArrayList<>();

        // getprop commands returns values in the format `[key]: [value]`
        // Regex matches string starting with a literal `[`,
        // followed by one or more characters that do not match a closing square bracket as the key,
        // followed by a literal `]: [`,
        // followed by one or more characters as the value,
        // followed by string ending with literal `]`
        // multiline values will be ignored
        Pattern propertiesPattern = Pattern.compile("^\\[([^]]+)]: \\[(.+)]$");

        BufferedReader bufferedReader = new BufferedReader(new StringReader(output));
        String line, key, value;
        while ((line = bufferedReader.readLine()) != null) {
            Matcher matcher = propertiesPattern.matcher(line);
            if (matcher.matches()) {
                key = matcher.group(1);
                value = matcher.group(2);
                if (key != null && value != null && !key.isEmpty() && !value.isEmpty()) {
                    systemProperties.add(key);
                    systemProperties.add(value);
                }
            }
        }
        return systemProperties.toArray(new String[0]);
    }

}
