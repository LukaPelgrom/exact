#import "Session.h"

@implementation FixturePresenter
@end

@implementation FixtureSession {
    ASWebAuthenticationSessionCompletionHandler _completion;
    NSURL *_url;
}
- (instancetype)initWithURL:(NSURL *)url callbackURLScheme:(NSString *)scheme
          completionHandler:(ASWebAuthenticationSessionCompletionHandler)completionHandler {
    self = [super init];
    _completion = [completionHandler copy];
    _url = url;
    return self;
}
- (BOOL)start {
    if ([_url.path isEqual:@"/hold"]) {
        FixturePresenter *presenter = self.presentationContextProvider;
        presenter.onStart(^{
            self->_completion([NSURL URLWithString:@"org.example.auth://return?state=s1&code=fixture"], nil);
        });
        return YES;
    }
    dispatch_async(dispatch_get_global_queue(QOS_CLASS_DEFAULT, 0), ^{
        dispatch_assert_queue_not(dispatch_get_main_queue());
        NSURLComponents *request = [NSURLComponents componentsWithURL:self->_url resolvingAgainstBaseURL:NO];
        NSString *state = nil;
        NSString *base = @"org.example.auth://return";
        for (NSURLQueryItem *item in request.queryItems) {
            if ([item.name isEqual:@"state"]) state = item.value;
        }
        if ([request.path isEqual:@"/cancel"]) {
            self->_completion(nil, [NSError errorWithDomain:NSURLErrorDomain code:NSURLErrorCancelled userInfo:nil]);
            return;
        }
        if ([request.path isEqual:@"/dismiss"]) {
            self->_completion(nil, [NSError errorWithDomain:ASWebAuthenticationSessionErrorDomain
                                                      code:ASWebAuthenticationSessionErrorCodeCanceledLogin
                                                  userInfo:nil]);
            return;
        }
        NSCAssert(state.length, @"Missing state on outgoing request");
        NSString *query = @"login_hint=user%2Btag%40example.com&nonce=q%2B%2Fw%3D%3D&raw=caf%E9&scope=openid+email&empty=&state=";
        if ([request.path isEqual:@"/query"] && ![request.percentEncodedQuery isEqual:[query stringByAppendingString:state]]) {
            self->_completion(nil, [NSError errorWithDomain:NSURLErrorDomain code:NSURLErrorBadURL userInfo:nil]);
            return;
        }
        if ([request.path isEqual:@"/mismatch"]) state = @"wrong";
        if ([request.path isEqual:@"/route"]) base = @"org.example.auth://elsewhere";
        if ([request.path isEqual:@"/slash"]) base = @"org.example.auth://return/";
        NSString *reply = [NSString stringWithFormat:@"%@?state=%@&code=fixture", base, state];
        if ([request.path isEqual:@"/duplicate"]) reply = [reply stringByAppendingFormat:@"&state=%@", state];
        if ([request.path isEqual:@"/fragment"]) reply = [reply stringByAppendingString:@"#wrong"];
        self->_completion([NSURL URLWithString:reply], nil);
    });
    return YES;
}
- (void)cancel {}
@end
