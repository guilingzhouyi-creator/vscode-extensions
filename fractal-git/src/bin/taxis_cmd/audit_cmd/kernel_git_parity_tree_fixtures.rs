//! Module: taxis_cmd::audit_cmd::kernel_git_parity_tree_fixtures — Nested Tree Parity Fixtures
//! File Path: src/bin/taxis_cmd/audit_cmd/kernel_git_parity_tree_fixtures.rs
//! Architecture Role: Holds the 12 declarative nested tree parity fixtures spanning mixed case,
//!   non-ASCII UTF-8 bytes, trailing-slash directory sorting (`40000`), executable/symlink modes,
//!   and gitlink entries (`160000`).
//! Domain Governance Rules: FGT-OBJ-001, FGT-ALG-001, FGT-PRF-001.

use fg_core::models::FileMode;

/// Declarative node specification used to materialize nested Git tree parity fixtures.
pub(super) enum TreeFixtureNode<'a> {
    /// Leaf blob entry with explicit POSIX mode and UTF-8 content.
    File {
        /// Entry filename relative to its parent tree.
        name: &'a str,
        /// Canonical POSIX file mode (e.g., regular or executable).
        mode: FileMode,
        /// UTF-8 blob contents hashed before tree insertion.
        content: &'a str,
    },
    /// Nested directory entry (`40000`) recursively materialized before the parent tree.
    Dir {
        /// Subdirectory name (sorted using canonical trailing `/` rule).
        name: &'a str,
        /// Child entries contained inside this directory.
        children: &'a [TreeFixtureNode<'a>],
    },
    /// Submodule commit reference (`160000`) pointing at a fixed 20-byte object id.
    Gitlink {
        /// Submodule mount name inside the tree.
        name: &'a str,
        /// Target commit SHA-1 hex string (40 lowercase chars).
        oid_hex: &'a str,
    },
}

const SINGLE_REGULAR: &[TreeFixtureNode<'_>] = &[TreeFixtureNode::File {
    name: "a.txt",
    mode: FileMode::RegularFile,
    content: "a\n",
}];

const MIXED_CASE: &[TreeFixtureNode<'_>] = &[
    TreeFixtureNode::File {
        name: "Zebra.txt",
        mode: FileMode::RegularFile,
        content: "z\n",
    },
    TreeFixtureNode::File {
        name: "apple.txt",
        mode: FileMode::RegularFile,
        content: "a\n",
    },
];

const LATIN_ACCENTED: &[TreeFixtureNode<'_>] = &[
    TreeFixtureNode::File {
        name: "École.txt",
        mode: FileMode::RegularFile,
        content: "e\n",
    },
    TreeFixtureNode::File {
        name: "ecole.txt",
        mode: FileMode::RegularFile,
        content: "e\n",
    },
];

const FOO_CHILDREN: &[TreeFixtureNode<'_>] = &[TreeFixtureNode::File {
    name: "inside.txt",
    mode: FileMode::RegularFile,
    content: "i\n",
}];

const SAME_PREFIX_DIR: &[TreeFixtureNode<'_>] = &[
    TreeFixtureNode::Dir {
        name: "foo",
        children: FOO_CHILDREN,
    },
    TreeFixtureNode::File {
        name: "foo-bar",
        mode: FileMode::RegularFile,
        content: "d\n",
    },
    TreeFixtureNode::File {
        name: "foo.c",
        mode: FileMode::RegularFile,
        content: "c\n",
    },
];

const EXEC_AND_SYMLINK: &[TreeFixtureNode<'_>] = &[
    TreeFixtureNode::File {
        name: "run.sh",
        mode: FileMode::ExecutableFile,
        content: "#!/bin/sh\n",
    },
    TreeFixtureNode::File {
        name: "link",
        mode: FileMode::Symlink,
        content: "target.txt",
    },
];

const SPACE_NAME: &[TreeFixtureNode<'_>] = &[TreeFixtureNode::File {
    name: "with space.txt",
    mode: FileMode::RegularFile,
    content: "s\n",
}];

const CORE_CHILDREN: &[TreeFixtureNode<'_>] = &[TreeFixtureNode::File {
    name: "main.rs",
    mode: FileMode::RegularFile,
    content: "fn main() {}\n",
}];

const SRC_CHILDREN: &[TreeFixtureNode<'_>] = &[TreeFixtureNode::Dir {
    name: "core",
    children: CORE_CHILDREN,
}];

const NESTED_DIRS: &[TreeFixtureNode<'_>] = &[TreeFixtureNode::Dir {
    name: "src",
    children: SRC_CHILDREN,
}];

const DOCS_CHILDREN: &[TreeFixtureNode<'_>] = &[TreeFixtureNode::File {
    name: "readme.md",
    mode: FileMode::RegularFile,
    content: "# docs\n",
}];

const DIR_AND_DOTTED: &[TreeFixtureNode<'_>] = &[
    TreeFixtureNode::Dir {
        name: "docs",
        children: DOCS_CHILDREN,
    },
    TreeFixtureNode::File {
        name: "docs.md",
        mode: FileMode::RegularFile,
        content: "# file\n",
    },
];

const GITLINK_TREE: &[TreeFixtureNode<'_>] = &[TreeFixtureNode::Gitlink {
    name: "vendor",
    oid_hex: "1234567890123456789012345678901234567890",
}];

const B_CHILDREN: &[TreeFixtureNode<'_>] = &[TreeFixtureNode::File {
    name: "child.txt",
    mode: FileMode::RegularFile,
    content: "child\n",
}];

const MANY_ENTRIES: &[TreeFixtureNode<'_>] = &[
    TreeFixtureNode::File {
        name: "A.txt",
        mode: FileMode::RegularFile,
        content: "upper\n",
    },
    TreeFixtureNode::File {
        name: "_under.txt",
        mode: FileMode::RegularFile,
        content: "under\n",
    },
    TreeFixtureNode::File {
        name: "a.txt",
        mode: FileMode::RegularFile,
        content: "lower\n",
    },
    TreeFixtureNode::File {
        name: "b-dash.txt",
        mode: FileMode::RegularFile,
        content: "dash\n",
    },
    TreeFixtureNode::File {
        name: "b.dot.txt",
        mode: FileMode::RegularFile,
        content: "dot\n",
    },
    TreeFixtureNode::Dir {
        name: "b",
        children: B_CHILDREN,
    },
    TreeFixtureNode::File {
        name: "阶段.md",
        mode: FileMode::RegularFile,
        content: "阶段\n",
    },
];

const ALPHA_CHILDREN: &[TreeFixtureNode<'_>] = &[TreeFixtureNode::File {
    name: "index.ts",
    mode: FileMode::RegularFile,
    content: "export {};\n",
}];

const BETA_CHILDREN: &[TreeFixtureNode<'_>] = &[TreeFixtureNode::File {
    name: "index.ts",
    mode: FileMode::RegularFile,
    content: "export {};\n",
}];

const PACKAGES_CHILDREN: &[TreeFixtureNode<'_>] = &[
    TreeFixtureNode::Dir {
        name: "alpha",
        children: ALPHA_CHILDREN,
    },
    TreeFixtureNode::Dir {
        name: "beta",
        children: BETA_CHILDREN,
    },
];

const DEEP_TWO_LEVELS: &[TreeFixtureNode<'_>] = &[TreeFixtureNode::Dir {
    name: "packages",
    children: PACKAGES_CHILDREN,
}];

/// Canonical 12-fixture matrix for nested tree OID and sort-order parity verification.
pub(super) const TREE_FIXTURES: [(&str, &[TreeFixtureNode<'_>]); 12] = [
    ("empty tree", &[]),
    ("single regular file", SINGLE_REGULAR),
    ("mixed case names", MIXED_CASE),
    ("latin accented names", LATIN_ACCENTED),
    ("same prefix file and directory", SAME_PREFIX_DIR),
    ("executable and symlink modes", EXEC_AND_SYMLINK),
    ("space inside name", SPACE_NAME),
    ("nested directories", NESTED_DIRS),
    ("directory name and dotted file", DIR_AND_DOTTED),
    ("gitlink entry", GITLINK_TREE),
    ("many entries across categories", MANY_ENTRIES),
    ("deep tree with directories at two levels", DEEP_TWO_LEVELS),
];
