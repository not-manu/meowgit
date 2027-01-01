((frontmatter_js_block) @injection.content
  (#set! injection.language "tsx"))

((script_element (raw_text) @injection.content)
  (#set! injection.language "tsx"))

((style_element (raw_text) @injection.content)
  (#set! injection.language "css"))

([(attribute_js_expr) (attribute_backtick_string)] @injection.content
  (#set! injection.language "tsx"))

((permissible_text) @injection.content
  (#set! injection.language "tsx"))
