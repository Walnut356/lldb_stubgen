use std::iter::Peekable;

use proc_macro2::{Delimiter, Group, Ident, Literal, Punct, Spacing, Span, TokenStream, TokenTree};

#[proc_macro]
pub fn sigs(input: proc_macro::TokenStream) -> proc_macro::TokenStream {
    let input = TokenStream::from(input);

    let mut input_iter = input.into_iter().peekable();
    let mut sigs = Vec::new();

    while input_iter.peek().is_some() {
        sigs.push(sig_inner(&mut input_iter));
        sigs.push(TokenTree::Punct(Punct::new(',', Spacing::Alone)).into());
    }

    TokenStream::from_iter([
        TokenTree::Ident(Ident::new("vec", Span::call_site())),
        TokenTree::Punct(Punct::new('!', Spacing::Alone)),
        TokenTree::Group(Group::new(Delimiter::Bracket, TokenStream::from_iter(sigs))),
    ])
    .into()
}

fn sig_inner(input: &mut Peekable<impl Iterator<Item = TokenTree>>) -> TokenStream {
    let mut assignments = vec![TokenStream::from_iter([
        TokenTree::Ident(Ident::new("params", Span::call_site())).into(),
        TokenTree::Punct(Punct::new(':', Spacing::Alone)).into(),
        handle_params(input),
        TokenTree::Punct(Punct::new(',', Spacing::Alone)).into(),
        TokenTree::Ident(Ident::new("ret", Span::call_site())).into(),
        TokenTree::Punct(Punct::new(':', Spacing::Alone)).into(),
    ])];

    match input.next() {
        Some(TokenTree::Punct(punct)) => {
            if let Some(TokenTree::Punct(p)) = input.next()
                && punct.as_char() == '-'
                && p.as_char() == '>'
            {
                assignments.push(handle_return(input));
            } else if punct.as_char() == ',' {
                assignments.push(TokenTree::Ident(Ident::new("None", Span::call_site())).into());
            }
        }
        None => assignments.push(TokenTree::Ident(Ident::new("None", Span::call_site())).into()),
        x => panic!("{x:?}"),
    }

    match input.peek().cloned() {
        Some(TokenTree::Punct(punct)) if punct.as_char() == ',' => {
            input.next();
        }
        _ => (),
    }

    TokenStream::from_iter([
        TokenTree::Ident(Ident::new("RawSig", Span::mixed_site())),
        TokenTree::Group(Group::new(
            Delimiter::Brace,
            TokenStream::from_iter(assignments),
        )),
    ])
}

fn handle_return(tokens: &mut Peekable<impl Iterator<Item = TokenTree>>) -> TokenStream {
    let next = tokens.next().expect("Expected return type after '->'");

    match next {
        TokenTree::Ident(ident) => TokenStream::from_iter([
            TokenTree::Ident(Ident::new("Some", Span::call_site())),
            TokenTree::Group(Group::new(
                Delimiter::Parenthesis,
                TokenStream::from_iter([
                    TokenTree::Literal(Literal::string(&ident.to_string())),
                    TokenTree::Punct(Punct::new('.', Spacing::Alone)),
                    TokenTree::Ident(Ident::new("into", Span::call_site())),
                    TokenTree::Group(Group::new(Delimiter::Parenthesis, TokenStream::new())),
                ]),
            )),
        ]),
        lit @ TokenTree::Literal(_) => TokenStream::from_iter([
            TokenTree::Ident(Ident::new("Some", Span::call_site())),
            TokenTree::Group(Group::new(
                Delimiter::Parenthesis,
                TokenStream::from_iter([
                    lit,
                    TokenTree::Punct(Punct::new('.', Spacing::Alone)),
                    TokenTree::Ident(Ident::new("into", Span::call_site())),
                    TokenTree::Group(Group::new(Delimiter::Parenthesis, TokenStream::new())),
                ]),
            )),
        ]),
        _ => panic!("Expected return type after '->'"),
    }
}

fn handle_params(input: &mut Peekable<impl Iterator<Item = TokenTree>>) -> TokenStream {
    let params = match input.peek().cloned() {
        Some(TokenTree::Group(group)) if !group.stream().is_empty() => {
            assert!(
                group.delimiter() == Delimiter::Parenthesis,
                "Expected group delimited by parenthesis"
            );

            input.next();

            let group_tokens = group.stream();

            if group_tokens.is_empty() {
                return TokenStream::new();
            }

            let mut stream = group_tokens.into_iter().peekable();

            let mut params = Vec::new();

            while stream.peek().is_some() {
                let is_self_or_cls;

                let param_name = match stream.next().unwrap() {
                    TokenTree::Ident(ident) => {
                        let ident_str = ident.to_string();
                        is_self_or_cls = ident_str == "self" || ident_str == "cls";
                        TokenTree::Literal(Literal::string(&ident_str))
                    }
                    TokenTree::Literal(literal) => {
                        is_self_or_cls = literal.to_string() == Literal::string("self").to_string()
                            || literal.to_string() == Literal::string("cls").to_string();
                        TokenTree::Literal(literal)
                    }
                    _ => panic!("Expected type name ident or string literal"),
                };

                let mut param_type = match stream.peek().cloned() {
                    Some(TokenTree::Punct(punct)) => {
                        stream.next();

                        match punct.as_char() {
                            ',' => TokenTree::Literal(Literal::string("")),
                            ':' => match stream.next().unwrap() {
                                lit @ TokenTree::Literal(_) => lit,
                                _ => panic!("Expected type name in the form of a string literal"),
                            },
                            _ => panic!("2"),
                        }
                    }
                    Some(_) => panic!("3"),
                    None => TokenTree::Literal(Literal::string("")),
                };

                if is_self_or_cls {
                    param_type = TokenTree::Literal(Literal::string(""));
                }

                let mut assignments = vec![
                    TokenTree::Ident(Ident::new("name", Span::call_site())),
                    TokenTree::Punct(Punct::new(':', Spacing::Alone)),
                    param_name,
                    TokenTree::Punct(Punct::new('.', Spacing::Alone)),
                    TokenTree::Ident(Ident::new("into", Span::call_site())),
                    TokenTree::Group(Group::new(Delimiter::Parenthesis, TokenStream::new())),
                    TokenTree::Punct(Punct::new(',', Spacing::Alone)),
                    TokenTree::Ident(Ident::new("ty", Span::call_site())),
                    TokenTree::Punct(Punct::new(':', Spacing::Alone)),
                    param_type,
                    TokenTree::Punct(Punct::new('.', Spacing::Alone)),
                    TokenTree::Ident(Ident::new("into", Span::call_site())),
                    TokenTree::Group(Group::new(Delimiter::Parenthesis, TokenStream::new())),
                    TokenTree::Punct(Punct::new(',', Spacing::Alone)),
                    TokenTree::Ident(Ident::new("default", Span::call_site())),
                    TokenTree::Punct(Punct::new(':', Spacing::Alone)),
                ];

                match stream.peek() {
                    Some(TokenTree::Punct(punct)) => match punct.as_char() {
                        ',' => {
                            stream.next();
                            assignments
                                .push(TokenTree::Ident(Ident::new("None", Span::call_site())));
                        }
                        '=' => {
                            stream.next();
                            match stream.next().unwrap() {
                                lit @ TokenTree::Literal(_) => assignments.extend([
                                    TokenTree::Ident(Ident::new("Some", Span::call_site())),
                                    TokenTree::Group(Group::new(
                                        Delimiter::Parenthesis,
                                        TokenStream::from_iter([
                                            lit,
                                            TokenTree::Punct(Punct::new('.', Spacing::Alone)),
                                            TokenTree::Ident(Ident::new("into", Span::call_site())),
                                            TokenTree::Group(Group::new(
                                                Delimiter::Parenthesis,
                                                TokenStream::new(),
                                            )),
                                        ]),
                                    )),
                                ]),
                                _ => panic!("4"),
                            };

                            if let Some(TokenTree::Punct(punct)) = stream.peek()
                                && punct.as_char() == ','
                            {
                                stream.next();
                            }
                        }
                        _ => panic!("5"),
                    },
                    _ => assignments.push(TokenTree::Ident(Ident::new("None", Span::call_site()))),
                }

                let mut param = TokenStream::from_iter([
                    TokenTree::Ident(Ident::new("RawParam", Span::mixed_site())),
                    TokenTree::Group(Group::new(
                        Delimiter::Brace,
                        TokenStream::from_iter([TokenStream::from_iter(assignments)]),
                    )),
                ]);

                params.push(param);
            }

            TokenStream::from_iter(
                params
                    .into_iter()
                    .flat_map(|x| [x, TokenTree::Punct(Punct::new(',', Spacing::Alone)).into()]),
            )
        }
        Some(TokenTree::Group(group)) => {
            input.next();
            TokenStream::new()
        }
        _ => TokenStream::new(),
    };

    TokenStream::from_iter([
        TokenTree::Ident(Ident::new("vec", Span::call_site())),
        TokenTree::Punct(Punct::new('!', Spacing::Alone)),
        TokenTree::Group(Group::new(
            Delimiter::Bracket,
            TokenStream::from_iter(params),
        )),
    ])
}
