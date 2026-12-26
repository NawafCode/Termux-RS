/*
 * Copyright (c) 2007, 2011, Oracle and/or its affiliates. All rights reserved.
 * DO NOT ALTER OR REMOVE COPYRIGHT NOTICES OR THIS FILE HEADER.
 *
 * This code is free software; you can redistribute it and/or modify it
 * under the terms of the GNU General Public License version 2 only, as
 * published by the Free Software Foundation.  Oracle designates this
 * particular file as subject to the "Classpath" exception as provided
 * by Oracle in the LICENSE file that accompanied this code.
 *
 * This code is distributed in the hope that it will be useful, but WITHOUT
 * ANY WARRANTY; without even the implied warranty of MERCHANTABILITY or
 * FITNESS FOR A PARTICULAR PURPOSE.  See the GNU General Public License
 * version 2 for more details (a copy is included in the LICENSE file that
 * accompanied this code).
 *
 * You should have received a copy of the GNU General Public License version
 * 2 along with this work; if not, write to the Free Software Foundation,
 * Inc., 51 Franklin St, Fifth Floor, Boston, MA 02110-1301 USA.
 *
 * Please contact Oracle, 500 Oracle Parkway, Redwood Shores, CA 94065 USA
 * or visit www.oracle.com if you need additional information or have any
 * questions.
 */

package reference;

/** {@code FilePermissions} with the mode bits of {@code stat(2)} in place of the set of permissions. */
public final class FilePermissionsReference {
    private FilePermissionsReference() { }

    private static final int OWNER_READ = 0400;
    private static final int OWNER_WRITE = 0200;
    private static final int OWNER_EXECUTE = 0100;
    private static final int GROUP_READ = 040;
    private static final int GROUP_WRITE = 020;
    private static final int GROUP_EXECUTE = 010;
    private static final int OTHERS_READ = 04;
    private static final int OTHERS_WRITE = 02;
    private static final int OTHERS_EXECUTE = 01;

    // Write string representation of permission bits to {@code sb}.
    private static void writeBits(StringBuilder sb, boolean r, boolean w, boolean x) {
        if (r) {
            sb.append('r');
        } else {
            sb.append('-');
        }
        if (w) {
            sb.append('w');
        } else {
            sb.append('-');
        }
        if (x) {
            sb.append('x');
        } else {
            sb.append('-');
        }
    }

    public static String formatMode(int mode) {
        StringBuilder sb = new StringBuilder(9);
        writeBits(sb, (mode & OWNER_READ) != 0, (mode & OWNER_WRITE) != 0,
            (mode & OWNER_EXECUTE) != 0);
        writeBits(sb, (mode & GROUP_READ) != 0, (mode & GROUP_WRITE) != 0,
            (mode & GROUP_EXECUTE) != 0);
        writeBits(sb, (mode & OTHERS_READ) != 0, (mode & OTHERS_WRITE) != 0,
            (mode & OTHERS_EXECUTE) != 0);
        return sb.toString();
    }

    private static boolean isSet(char c, char setValue) {
        if (c == setValue)
            return true;
        if (c == '-')
            return false;
        throw new IllegalArgumentException("Invalid mode");
    }
    private static boolean isR(char c) { return isSet(c, 'r'); }
    private static boolean isW(char c) { return isSet(c, 'w'); }
    private static boolean isX(char c) { return isSet(c, 'x'); }

    public static int parseMode(String perms) {
        if (perms.length() != 9)
            throw new IllegalArgumentException("Invalid mode");
        int result = 0;
        if (isR(perms.charAt(0))) result |= OWNER_READ;
        if (isW(perms.charAt(1))) result |= OWNER_WRITE;
        if (isX(perms.charAt(2))) result |= OWNER_EXECUTE;
        if (isR(perms.charAt(3))) result |= GROUP_READ;
        if (isW(perms.charAt(4))) result |= GROUP_WRITE;
        if (isX(perms.charAt(5))) result |= GROUP_EXECUTE;
        if (isR(perms.charAt(6))) result |= OTHERS_READ;
        if (isW(perms.charAt(7))) result |= OTHERS_WRITE;
        if (isX(perms.charAt(8))) result |= OTHERS_EXECUTE;
        return result;
    }

}
