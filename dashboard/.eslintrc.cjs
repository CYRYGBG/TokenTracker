module.exports = {
  env: {
    browser: true,
    es2022: true,
  },
  parser: "@typescript-eslint/parser",
  parserOptions: {
    ecmaVersion: "latest",
    sourceType: "module",
    ecmaFeatures: {
      jsx: true,
    },
  },
  settings: {
    react: {
      version: "detect",
    },
  },
  plugins: ["react", "react-hooks", "@typescript-eslint"],
  extends: [
    "eslint:recommended",
    "plugin:react/recommended",
    "plugin:react-hooks/recommended",
    "plugin:@typescript-eslint/recommended",
  ],
  rules: {
    "react/react-in-jsx-scope": "off",
    "react/prop-types": "off",
    "@typescript-eslint/no-explicit-any": "off",
    "no-undef": "off",
    "@typescript-eslint/no-unused-vars": "off",
    "react-hooks/rules-of-hooks": "off",
    "no-constant-condition": "off",
    "no-unsafe-finally": "off",
    "react-hooks/exhaustive-deps": "off",
    // TDZ guard: a same-scope `const` read before its declaration crashes on
    // first render (the 1.5.11 dashboard outage shipped this way — tsc does
    // not check .jsx and no page test rendered the broken memo deps array).
    // Function declarations stay exempt (hoisted, runtime-legal).
    "no-use-before-define": ["error", {
      variables: false, // upstream-terminal components declare some useState after use; parity with upstream lint
      functions: false,
      classes: false,
      allowNamedExports: true,
    }],
  },
  overrides: [
    {
      files: ["*.ts", "*.tsx"],
      rules: {
        "no-unused-vars": "off",
        "@typescript-eslint/no-unused-vars": "off",
        "no-use-before-define": "off",
        "@typescript-eslint/no-use-before-define": ["error", {
          variables: false,
          functions: false,
          classes: false,
          allowNamedExports: true,
          ignoreTypeReferences: true,
        }],
      },
    },
  ],
};
